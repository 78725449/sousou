//! Telegram Managed Bots 接入（系统级 BOT 专属）：
//! - 通过 Bot API 10.5 `setMySettings { can_manage_bots: true }` 自动开启「Bot Management Mode」
//!   （用 teloxide 公开的 `Payload` + `JsonRequest` 扩展点，请求链路与内置方法一致）；
//! - `managed_bot` 更新走 teloxide 标准类型 `UpdateKind::ManagedBot(ManagedBotUpdated)` /
//!   `Update::filter_managed_bot()`；dispatcher 依 dptree handler description 自动把
//!   `AllowedUpdate::ManagedBot` 纳入 `allowed_updates`；
//! - 收到 `managed_bot` 后调用 `Requester::get_managed_bot_token` 取 Token，再走与手动转发相同的
//!   `sub_bot::bind_bot_instance(UserClone)` 绑定流程。

use crate::profile::bot_for_token;
use serde::Serialize;
use teloxide::requests::{JsonRequest, Payload, Request, Requester};
use teloxide::types::{True, UserId};

/// Bot API 10.5 `setMySettings` 的 payload（上游 PR #1470 的 teloxide 尚未生成该方法的类型）。
///
/// 参数名与 Telegram Bot API 文档一致（snake_case）。`Payload::NAME` 即 Bot API 方法名，
/// teloxide 的 `request_json` 会拼成 `<api_base>/bot<token>/setMySettings` 并解包 `TelegramResponse`。
#[derive(Debug, Clone, Serialize)]
struct SetMySettings {
    can_manage_bots: bool,
}

impl Payload for SetMySettings {
    type Output = True;
    const NAME: &'static str = "setMySettings";
}

/// Bot API 10.5：`setMySettings { can_manage_bots: true }`，由系统 BOT 自身 Token 开启 Bot Management Mode。
pub async fn enable_management_mode(token: &str) -> Result<(), String> {
    let bot = bot_for_token(token);
    let req = JsonRequest::new(bot, SetMySettings { can_manage_bots: true });
    req.send()
        .await
        .map(|_| ())
        .map_err(|e| format!("setMySettings: {e}"))
}

/// Bot API 10.5：`getManagedBotToken { user_id }`，user_id 为被管理 Bot 的用户 ID。
/// 走 teloxide 的 `Requester::get_managed_bot_token` 标准请求。
pub async fn fetch_managed_bot_token(
    manager_token: &str,
    managed_bot_user_id: i64,
) -> Result<String, String> {
    let bot = bot_for_token(manager_token);
    let token = bot
        .get_managed_bot_token(UserId(managed_bot_user_id.max(0) as u64))
        .await
        .map_err(|e| format!("getManagedBotToken: {e}"))?;
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("getManagedBotToken returned an empty token".to_string());
    }
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use teloxide::types::{AllowedUpdate, Update, UpdateKind};

    fn parse_update(value: serde_json::Value) -> Update {
        let text = serde_json::to_string(&value).expect("re-encode update");
        serde_json::from_str::<Update>(&text).expect("update must decode")
    }

    /// `managed_bot` 更新解成强类型 `UpdateKind::ManagedBot(ManagedBotUpdated)`。
    #[test]
    fn managed_bot_update_decodes_to_typed_variant() {
        let update = parse_update(json!({
            "update_id": 10,
            "managed_bot": {
                "user": { "id": 42, "is_bot": false, "first_name": "Alice" },
                "bot": { "id": 9001, "is_bot": true, "first_name": "MyBot", "username": "my_clone_bot" }
            }
        }));
        match update.kind {
            UpdateKind::ManagedBot(ev) => {
                assert_eq!(ev.user.id.0, 42);
                assert_eq!(ev.bot.id.0, 9001);
                assert_eq!(ev.bot.username.as_deref(), Some("my_clone_bot"));
            }
            other => panic!("managed_bot 应解成 ManagedBot，实际 {other:?}"),
        }
    }

    /// 回归：普通私聊 `/start` 必须解成 `UpdateKind::Message`（2026-12-28 修复的「/start 不回」）。
    #[test]
    fn plain_private_start_message_decodes_as_message() {
        let update = parse_update(json!({
            "update_id": 100,
            "message": {
                "message_id": 1,
                "from": {"id": 123, "is_bot": false, "first_name": "U", "username": "u", "language_code": "zh-hans"},
                "chat": {"id": 123, "first_name": "U", "username": "u", "type": "private"},
                "date": 1767000000,
                "text": "/start",
                "entities": [{"type": "bot_command", "offset": 0, "length": 6}]
            }
        }));
        assert!(matches!(update.kind, UpdateKind::Message(_)));
    }

    /// `AllowedUpdate::ManagedBot` 的线上名称必须是 `managed_bot`（dispatcher 据此传 allowed_updates）。
    #[test]
    fn allowed_update_managed_bot_serializes_to_wire_name() {
        assert_eq!(
            serde_json::to_value(AllowedUpdate::ManagedBot).unwrap(),
            json!("managed_bot")
        );
    }

    /// 自定义 `setMySettings` payload：字段名与 @BotFather/Bot API 文档一致，方法名走 `Payload::NAME`。
    #[test]
    fn set_my_settings_payload_serializes_can_manage_bots() {
        assert_eq!(<SetMySettings as Payload>::NAME, "setMySettings");
        let body = serde_json::to_value(SetMySettings { can_manage_bots: true }).unwrap();
        assert_eq!(body, json!({ "can_manage_bots": true }));
    }
}
