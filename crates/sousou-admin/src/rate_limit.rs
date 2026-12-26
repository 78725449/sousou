//! X-4：WebApp 写接口的进程内限流。
//!
//! 离线环境不能引入 `tower_governor`，这里用固定窗口计数器自实现：
//! `Mutex<HashMap<key, (窗口起点, 计数)>>`，窗口 60s。挂点是整台 admin router 上的
//! 一层中间件（[`rate_limit_writes`]），只对写路径生效（见 [`is_limited_write`]），
//! 阈值取得很宽：正常用户与契约测试都打不到，但能挡住刷写接口的洪流。
//!
//! 分桶键优先级：验签通过的 Telegram uid → `X-Forwarded-For` 首跳 → 共享 `anon` 桶。
//! 验签走 `webapp_auth::verify_init_data`（纯计算、无写库副作用），因此不会像
//! `webapp_session` 那样顺带 `upsert_user_profile`；同时伪造 initData 只会落到自己的
//! 桶里，无法借换 key 绕过限流。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::AdminState;

/// 固定窗口长度：60s。
pub(crate) const WINDOW: Duration = Duration::from_secs(60);

/// 每个 key 每窗口允许的写请求数。
///
/// 契约测试对单个写端点的调用最多个位数、匿名调用全文件合计不到 20 次，且每个测试
/// 文件是独立进程；1000/分钟对正常用户等于不设防，但足以挡住单用户/单来源的写接口
/// 洪流，也不会把既有契约测试打挂。
pub(crate) const LIMIT: u32 = 1000;

/// 进程内固定窗口限流器。
pub(crate) struct FixedWindowLimiter {
    window: Duration,
    limit: u32,
    buckets: Mutex<HashMap<String, (Instant, u32)>>,
}

impl FixedWindowLimiter {
    pub(crate) fn new(window: Duration, limit: u32) -> Self {
        Self {
            window,
            limit,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// 记录一次请求；未超限返回 true，超限返回 false。
    fn check(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut buckets = match self.buckets.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        // 顺手清掉已出窗的条目，长跑进程不会无限攒 key。
        buckets.retain(|_, entry| now.duration_since(entry.0) < self.window);
        let expired = match buckets.get(key) {
            Some(entry) => now.duration_since(entry.0) >= self.window,
            None => true,
        };
        if expired {
            buckets.insert(key.to_string(), (now, 1));
            return true;
        }
        if let Some(entry) = buckets.get_mut(key) {
            if entry.1 >= self.limit {
                return false;
            }
            entry.1 += 1;
        }
        true
    }
}

/// 全局单例：admin 进程内共享一张限流表（与 router 生命周期无关，`AdminState` 不加字段）。
pub(crate) fn write_limiter() -> &'static FixedWindowLimiter {
    static LIMITER: OnceLock<FixedWindowLimiter> = OnceLock::new();
    LIMITER.get_or_init(|| FixedWindowLimiter::new(WINDOW, LIMIT))
}

/// 只对以下写路径限流：搜索解释（写热搜/搜索日志）、点赞/直开上报、外链打开、
/// 钱包下单、发现页反馈与事件、偏好写入。其余路径（所有 GET、admin 端点、
/// `/api/webapp/preferences` 的 GET）直接放行，不做任何计数。
fn is_limited_write(method: &Method, path: &str) -> bool {
    matches!(
        (method.as_str(), path),
        ("POST", "/api/search/explain")
            | ("POST", "/api/search/like")
            | ("POST", "/api/search/result-open")
            | ("POST", "/api/traffic/open")
            | ("POST", "/api/webapp/wallet/order")
            | ("POST", "/api/webapp/discovery/feedback")
            | ("POST", "/api/webapp/discovery/events")
            | ("PUT", "/api/webapp/preferences")
    )
}

/// 验签拿到 Telegram uid（纯计算：只做 HMAC，不写库）。伪造/缺失 initData 返回 None。
fn verified_uid(headers: &HeaderMap, st: &AdminState) -> Option<i64> {
    let init_data = headers.get("x-telegram-init-data")?.to_str().ok()?;
    let tokens: Vec<String> = st
        .config
        .bot_endpoints
        .iter()
        .filter(|b| !b.token.trim().is_empty())
        .map(|b| b.token.clone())
        .collect();
    let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    crate::webapp_auth::verify_init_data(init_data, &refs, now, crate::WEBAPP_INIT_MAX_AGE_SECS)
        .map(|u| u.id)
}

/// 限流键：验签 uid → `X-Forwarded-For` 首跳（生产由反代填入）→ 共享 `anon like` 桶。
/// 没走 uid 分桶的匿名请求再补一个 initData 摘要，避免同一 NAT 出口的多台设备互相挤占
/// （initData 本身不验签，仅作分桶盐）。
fn rate_key(headers: &HeaderMap, st: &AdminState) -> String {
    if let Some(uid) = verified_uid(headers, st) {
        return format!("uid:{uid}");
    }
    if let Some(first) = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("ip:{first}");
    }
    if let Some(init_data) = headers
        .get("x-telegram-init-data")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
    {
        let digest = Sha256::digest(init_data.as_bytes());
        let mut short = String::with_capacity(16);
        for b in &digest[..8] {
            short.push_str(&format!("{b:02x}"));
        }
        return format!("init:{short}");
    }
    "anon".to_string()
}

/// X-4 限流中间件：命中写路径且超出窗口限额时返回 429，其余直接放行。
pub(crate) async fn rate_limit_writes(
    State(st): State<AdminState>,
    headers: HeaderMap,
    req: Request,
    next: Next,
) -> Response {
    if !is_limited_write(req.method(), req.uri().path()) {
        return next.run(req).await;
    }
    if !write_limiter().check(&rate_key(&headers, &st)) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "too many requests, please slow down" })),
        )
            .into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_window_allows_up_to_limit_then_rejects_until_next_window() {
        let limiter = FixedWindowLimiter::new(Duration::from_secs(60), 3);
        assert!(limiter.check("uid:1"));
        assert!(limiter.check("uid:1"));
        assert!(limiter.check("uid:1"));
        assert!(!limiter.check("uid:1"), "4th call in the same window is rejected");
        // Other buckets are unaffected.
        assert!(limiter.check("uid:2"));
    }

    #[test]
    fn window_expiry_resets_the_bucket() {
        let limiter = FixedWindowLimiter::new(Duration::from_millis(50), 1);
        assert!(limiter.check("uid:1"));
        assert!(!limiter.check("uid:1"));
        std::thread::sleep(Duration::from_millis(80));
        assert!(limiter.check("uid:1"), "a new window grants a fresh budget");
    }

    #[test]
    fn only_write_paths_are_limited() {
        let post = Method::POST;
        let get = Method::GET;
        let put = Method::PUT;
        assert!(is_limited_write(&post, "/api/search/explain"));
        assert!(is_limited_write(&post, "/api/search/like"));
        assert!(is_limited_write(&post, "/api/search/result-open"));
        assert!(is_limited_write(&post, "/api/traffic/open"));
        assert!(is_limited_write(&post, "/api/webapp/wallet/order"));
        assert!(is_limited_write(&put, "/api/webapp/preferences"));
        assert!(is_limited_write(&post, "/api/webapp/discovery/feedback"));
        assert!(is_limited_write(&post, "/api/webapp/discovery/events"));
        assert!(!is_limited_write(&get, "/api/search/explain"), "reads are never throttled");
        assert!(!is_limited_write(&get, "/api/webapp/preferences"));
        assert!(!is_limited_write(&post, "/api/webapp/growth/index"));
        assert!(!is_limited_write(&post, "/api/admin/algorithm-weights"));
    }
}
