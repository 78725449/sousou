//! 用户资料与封禁判定的本地节流缓存。
//!
//! 从 `handlers/message.rs` 按职责纵切：这里只回答「这条消息要不要写库 / 要不要拦」，
//! 不碰搜索、命令、群管等主链逻辑。`handle_message` 仍是唯一调用方。

use super::*;

use dashmap::DashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::LazyLock;
// `Duration` 已由 `handlers.rs` 的 `use tokio::time::Duration` 经 `use super::*` 带入，
// 这里只取 `Instant`，避免同名类型重复导入（E0252）。
use std::time::{Duration, Instant};

/// 每条消息固定 2-3 次 PG 中的两次写入/读取的本地节流：同一 uid 的
/// `tg_users` 展示资料（昵称 / @username）相同内容在窗口内只写一次。
/// 昵称/用户名在 Telegram 侧变化时内容指纹变化，会立刻突破窗口重新落库，
/// 因此不存在「昵称变更被延迟 60s 覆盖」的问题。
const PROFILE_WRITE_TTL: Duration = Duration::from_secs(60);
static PROFILE_WRITE_LAST: LazyLock<DashMap<i64, (u64, Instant)>> =
    LazyLock::new(DashMap::new);

/// 封禁拦截读取的短 TTL 缓存：同一 uid 30s 内复用上一次的封禁判定结果。
/// 封禁生效到拦截之间最多 30s 窗口，与 `sub_bot.rs` 的 30s 缓存同量级；
/// `callbacks.rs` / MiniApp 入口仍是独立实时读取，不受此缓存影响。
const BAN_READ_TTL: Duration = Duration::from_secs(30);
static BAN_READ_CACHE: LazyLock<DashMap<i64, (Instant, Option<sousou_core::UserBan>)>> =
    LazyLock::new(DashMap::new);

/// 与 `sub_bot.rs::token_fingerprint` 同口径的内容指纹。
fn profile_fingerprint(tg_user_id: i64, username: &str, nickname: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    tg_user_id.hash(&mut hasher);
    username.hash(&mut hasher);
    nickname.hash(&mut hasher);
    hasher.finish()
}

/// 用户展示资料缓存（昵称 / @username）：每条消息顺手刷新，但相同内容在
/// 60s 窗口内只写一次库，避免每条消息都产生一次 PG 写。
pub(super) async fn maybe_write_user_profile(
    storage: &dyn sousou_core::StorageRepository,
    tg_user_id: i64,
    username: &str,
    nickname: &str,
) {
    let fp = profile_fingerprint(tg_user_id, username, nickname);
    let now = Instant::now();
    let mut skip = false;
    {
        if let Some(last) = PROFILE_WRITE_LAST.get(&tg_user_id) {
            if last.0 == fp && now.duration_since(last.1) < PROFILE_WRITE_TTL {
                skip = true;
            }
        }
    }
    if skip {
        return;
    }
    PROFILE_WRITE_LAST.insert(tg_user_id, (fp, now));
    crate::features::system::upsert_user_profile(
        storage,
        &sousou_core::TgUserProfile {
            tg_user_id,
            username: username.to_string(),
            nickname: nickname.to_string(),
        },
    ).await;
}

/// 读取用户封禁记录，带 30s 本地缓存（缓存的是「上一次读到的结果」，含
/// `None`，因此解封后同样最多 30s 内恢复放行）。
pub(super) async fn get_user_ban_cached(
    storage: &dyn sousou_core::StorageRepository,
    tg_user_id: i64,
) -> Result<Option<sousou_core::UserBan>> {
    let now = Instant::now();
    if let Some(entry) = BAN_READ_CACHE.get(&tg_user_id) {
        let (at, cached) = entry.value();
        if now.duration_since(*at) < BAN_READ_TTL {
            return Ok(cached.clone());
        }
    }
    let result = storage.get_user_ban(tg_user_id).await?;
    BAN_READ_CACHE.insert(tg_user_id, (now, result.clone()));
    Ok(result)
}
