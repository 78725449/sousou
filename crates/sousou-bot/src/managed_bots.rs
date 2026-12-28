//! Telegram Managed Bots 接入（系统级 BOT 专属）：
//! - 通过 Bot API 10.5 `setMySettings { can_manage_bots: true }` 自动开启「Bot Management Mode」；
//! - 用独立的原始长轮询监听器显式订阅 `managed_bot`（teloxide 0.17 的 AllowedUpdate 尚未含该类型），
//!   未知更新由 teloxide 落入 `UpdateKind::Error(Value)` 并保留原始 JSON；
//! - 收到 `managed_bot` 后调用 `getManagedBotToken` 取 Token，再走与手动转发相同的
//!   `sub_bot::bind_bot_instance(UserClone)` 绑定流程。

use crate::profile::bot_for_token;
use futures::stream::Stream;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::pin::Pin;
use std::time::Duration;
use teloxide::stop::{mk_stop_token, StopFlag, StopToken};
use teloxide::types::{AllowedUpdate, Update, UpdateId, UpdateKind};
use teloxide::update_listeners::{AsUpdateStream, UpdateListener};
use teloxide::Bot;

/// 显式订阅的更新类型：包含 teloxide 已支持的全部类型 + chat_member + managed_bot。
const ALLOWED_UPDATES: &[&str] = &[
    "message",
    "edited_message",
    "channel_post",
    "edited_channel_post",
    "business_connection",
    "business_message",
    "edited_business_message",
    "deleted_business_messages",
    "message_reaction",
    "message_reaction_count",
    "inline_query",
    "chosen_inline_result",
    "callback_query",
    "shipping_query",
    "pre_checkout_query",
    "purchased_paid_media",
    "poll",
    "poll_answer",
    "my_chat_member",
    "chat_member",
    "chat_join_request",
    "chat_boost",
    "removed_chat_boost",
    // Bot API 10.5 新增；teloxide-core 0.13 的 AllowedUpdate 尚无此变体。
    "managed_bot",
];

fn method_url(bot: &Bot, method: &str) -> String {
    let mut url = bot.api_url();
    if let Ok(mut segments) = url.path_segments_mut() {
        segments.push(&format!("bot{}", bot.token()));
        segments.push(method);
    }
    url.to_string()
}

/// 直接调用 Bot API（保留系统配置的 BOT_API_BASE / TELOXIDE_API_URL 中转）。
pub async fn call_api(token: &str, method: &str, body: Value) -> Result<Value, String> {
    let bot = bot_for_token(token);
    let url = method_url(&bot, method);
    let resp = bot
        .client()
        .post(url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("{method}: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("{method} decode: {e}"))?;
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{method} json: {e} ({text})"))?;
    if val.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(val.get("result").cloned().unwrap_or(Value::Null))
    } else {
        Err(format!(
            "{method} failed ({status}): {}",
            val.get("description")
                .and_then(Value::as_str)
                .unwrap_or(text.as_str())
        ))
    }
}

/// Bot API 10.5：`setMySettings { can_manage_bots: true }`，由系统 BOT 自身 Token 开启 Bot Management Mode。
pub async fn enable_management_mode(token: &str) -> Result<(), String> {
    call_api(token, "setMySettings", json!({ "can_manage_bots": true }))
        .await
        .map(|_| ())
}

/// Bot API 10.5：`getManagedBotToken { user_id }`，user_id 为被管理 Bot 的用户 ID。
pub async fn fetch_managed_bot_token(
    manager_token: &str,
    managed_bot_user_id: i64,
) -> Result<String, String> {
    let value = call_api(
        manager_token,
        "getManagedBotToken",
        json!({ "user_id": managed_bot_user_id }),
    )
    .await?;
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "getManagedBotToken returned an empty token".to_string())
}

/// 管理 Bot 创建/更新事件（ManagedBotUpdated）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedBotEvent {
    pub creator_uid: i64,
    pub bot_id: i64,
    pub bot_username: String,
}

/// 从原始 `managed_bot` 更新 JSON 解析出创建者、被管理 Bot ID / 用户名。
pub fn parse_managed_bot_update(update: &Value) -> Option<ManagedBotEvent> {
    let managed = update.get("managed_bot")?;
    let creator_uid = managed.get("user")?.get("id")?.as_i64()?;
    let bot = managed.get("bot")?;
    let bot_id = bot.get("id")?.as_i64()?;
    let bot_username = bot
        .get("username")?
        .as_str()?
        .trim()
        .trim_start_matches('@')
        .to_string();
    if creator_uid <= 0 || bot_id <= 0 || bot_username.is_empty() {
        return None;
    }
    Some(ManagedBotEvent {
        creator_uid,
        bot_id,
        bot_username,
    })
}

async fn raw_get_updates(
    bot: &Bot,
    offset: i32,
    include_managed: bool,
) -> Result<Vec<Update>, String> {
    let allowed: Vec<&str> = if include_managed {
        ALLOWED_UPDATES.to_vec()
    } else {
        ALLOWED_UPDATES
            .iter()
            .copied()
            .filter(|u| *u != "managed_bot")
            .collect()
    };
    let url = method_url(bot, "getUpdates");
    let body = json!({
        "offset": offset,
        "timeout": 10,
        "limit": 100,
        "allowed_updates": allowed,
    });
    let resp = bot
        .client()
        .post(url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("getUpdates: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("getUpdates decode: {e}"))?;
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| format!("getUpdates json: {e}"))?;
    if val.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(format!(
            "{status}: {}",
            val.get("description")
                .and_then(Value::as_str)
                .unwrap_or(text.as_str())
        ));
    }
    let arr = val
        .get("result")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        let id = v.get("update_id").and_then(Value::as_i64).unwrap_or(0).max(0) as u32;
        match decode_update(&v) {
            Ok(u) => {
                if let UpdateKind::Error(err) = &u.kind {
                    // teloxide 认不出类型或字段不全（managed_bot / 新更新类型）→ 保留原始 JSON，
                    // 交给 dptree 的 Error(Value) 分支处理（managed_bot 就走这条路）。
                    tracing::debug!("managed bot polling: update {id} falls through to Error: {err:?}");
                }
                out.push(u);
            }
            Err(e) => {
                tracing::warn!("managed bot polling: raw update {id} decode failed: {e}");
                out.push(Update {
                    id: UpdateId(id),
                    kind: UpdateKind::Error(v),
                });
            }
        }
    }
    Ok(out)
}

/// 把一条原始 update JSON 解成 teloxide `Update`。
///
/// **必须走 `from_str`，不能用 `from_value`**：teloxide-core 0.13 的 `UpdateKind` 自定义
/// 反序列化先试 `next_key::<&str>()`（借用 key），`from_value` 拿不到借用字符串，
/// 会把**每一条** update 静默降成 `UpdateKind::Error(Object {})`（实测：from_value → Error {},
/// from_str → 正常 Message）。2026-12-28 修复「机器人收到 /start 不回」时发现。
///
/// `managed_bot` 这类 teloxide 不认识的类型会得到 `Ok(Update { kind: Error(raw) })`。
fn decode_update(value: &Value) -> Result<Update, String> {
    let id = value.get("update_id").and_then(Value::as_i64).unwrap_or(0).max(0) as u32;
    let text = serde_json::to_string(value).map_err(|e| format!("re-encode update {id}: {e}"))?;
    serde_json::from_str::<Update>(&text).map_err(|e| format!("decode update {id}: {e}"))
}

/// 系统级 BOT 专用长轮询监听器：显式带 `managed_bot` 的 allowed_updates，其余行为与 teloxide 默认轮询一致
/// （长轮询 10s / 100 条 / offset 确认 / 停止令牌 / 错误退避）。
pub struct ManagedBotPolling {
    bot: Bot,
    stop_token: StopToken,
    stop_flag: Pin<Box<StopFlag>>,
    buffer: VecDeque<Update>,
    include_managed: bool,
}

impl ManagedBotPolling {
    pub fn new(bot: Bot) -> Self {
        let (token, flag) = mk_stop_token();
        Self {
            bot,
            stop_token: token,
            stop_flag: Box::pin(flag),
            buffer: VecDeque::new(),
            include_managed: true,
        }
    }
}

impl<'a> AsUpdateStream<'a> for ManagedBotPolling {
    type StreamErr = String;
    type Stream = Pin<Box<dyn Stream<Item = Result<Update, String>> + Send + 'a>>;

    fn as_stream(&'a mut self) -> Self::Stream {
        struct State {
            bot: Bot,
            offset: i32,
            stop_flag: Pin<Box<StopFlag>>,
            buffer: VecDeque<Update>,
            include_managed: bool,
        }
        let state = State {
            bot: self.bot.clone(),
            offset: 0,
            stop_flag: self.stop_flag.clone(),
            buffer: std::mem::take(&mut self.buffer),
            include_managed: self.include_managed,
        };
        let stream = futures::stream::unfold(state, |mut st| async move {
            loop {
                if let Some(update) = st.buffer.pop_front() {
                    return Some((Ok(update), st));
                }
                if st.stop_flag.is_stopped() {
                    return None;
                }
                let fetch = raw_get_updates(&st.bot, st.offset, st.include_managed);
                tokio::pin!(fetch);
                let res = tokio::select! {
                    _ = st.stop_flag.as_mut() => return None,
                    res = &mut fetch => res,
                };
                match res {
                    Ok(updates) => {
                        for update in updates {
                            let next = update.id.0 as i32 + 1;
                            if next > st.offset {
                                st.offset = next;
                            }
                            st.buffer.push_back(update);
                        }
                    }
                    Err(err) => {
                        tracing::warn!("managed bot polling: {err}");
                        if st.include_managed
                            && err.to_ascii_lowercase().contains("allowed_updates")
                        {
                            st.include_managed = false;
                            tracing::warn!(
                                "managed bot polling: retrying without managed_bot in allowed_updates"
                            );
                            continue;
                        }
                        tokio::select! {
                            _ = st.stop_flag.as_mut() => return None,
                            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                        }
                    }
                }
            }
        });
        Box::pin(stream)
    }
}

impl UpdateListener for ManagedBotPolling {
    type Err = String;

    fn stop_token(&mut self) -> StopToken {
        self.stop_token.clone()
    }

    fn hint_allowed_updates(&mut self, _hint: &mut dyn Iterator<Item = AllowedUpdate>) {
        // 故意忽略：系统 BOT 始终发送带 "managed_bot" 的显式 allowed_updates 列表。
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_managed_bot_update() {
        let value = json!({
            "update_id": 10,
            "managed_bot": {
                "user": { "id": 42, "is_bot": false, "first_name": "Alice" },
                "bot": { "id": 9001, "is_bot": true, "first_name": "MyBot", "username": "my_clone_bot" }
            }
        });
        assert_eq!(
            parse_managed_bot_update(&value),
            Some(ManagedBotEvent {
                creator_uid: 42,
                bot_id: 9001,
                bot_username: "my_clone_bot".to_string(),
            })
        );
        assert!(parse_managed_bot_update(&json!({ "update_id": 1 })).is_none());
    }

    #[test]
    fn builds_bot_api_method_url() {
        let bot = Bot::new("123456:ABC");
        assert_eq!(
            method_url(&bot, "setMySettings"),
            "https://api.telegram.org/bot123456:ABC/setMySettings"
        );
        assert_eq!(
            method_url(&bot, "getManagedBotToken"),
            "https://api.telegram.org/bot123456:ABC/getManagedBotToken"
        );
    }

    #[test]
    fn allowed_updates_include_managed_bot() {
        assert!(ALLOWED_UPDATES.contains(&"managed_bot"));
        assert!(ALLOWED_UPDATES.contains(&"chat_member"));
        assert!(ALLOWED_UPDATES.contains(&"callback_query"));
    }

    /// 回归：`decode_update` 必须把普通私聊 `/start` 解成 `UpdateKind::Message`。
    ///
    /// 旧实现用 `serde_json::from_value::<Update>`，teloxide-core 0.13 的 `UpdateKind`
    /// 自定义反序列化拿不到借用 key，把每条 update 静默变成 `UpdateKind::Error(Object {})`
    /// → `dispatcher` 只打一条 "Cannot parse an update" 就丢弃（机器人看起来「收到 /start 不回」）。
    #[test]
    fn decode_update_parses_plain_private_start_message() {
        let value = json!({
            "update_id": 100,
            "message": {
                "message_id": 1,
                "from": {"id": 123, "is_bot": false, "first_name": "U", "username": "u", "language_code": "zh-hans"},
                "chat": {"id": 123, "first_name": "U", "username": "u", "type": "private"},
                "date": 1767000000,
                "text": "/start",
                "entities": [{"type": "bot_command", "offset": 0, "length": 6}]
            }
        });
        let parsed = decode_update(&value).expect("update must decode");
        assert!(
            matches!(parsed.kind, UpdateKind::Message(_)),
            "普通 /start 应解成 Message，实际 {:?}",
            std::mem::discriminant(&parsed.kind)
        );

        // `managed_bot` 仍应落入 Error(Value) 保留原始 JSON（dptree 专用分支依赖它）
        let managed = json!({
            "update_id": 101,
            "managed_bot": {"user": {"id": 42, "is_bot": false, "first_name": "A"},
                            "bot": {"id": 9, "is_bot": true, "first_name": "B", "username": "b"}}
        });
        let parsed = decode_update(&managed).expect("managed_bot must decode");
        assert!(matches!(parsed.kind, UpdateKind::Error(_)));
    }
}
