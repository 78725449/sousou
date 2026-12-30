//! 窄端口（docs/command-subject-contract.md §8、§6 编译期约束 2）。
//!
//! 流程只通过这些中性端口拿依赖：**拿不到 Telegram 对象**（没有 `Message` /
//! `CallbackQuery` / `chat_id` / `message_id`）。
//!
//! 真端口（storage / search / payment）在后续步骤接入；测试用 `FakePort`。

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

/// 动作执行结果（中性）：只表达「做了什么」，不表达「发什么消息」。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PortResult {
    /// 结果数据（读类动作的返回值；写给 render 层去展示）。
    pub data: BTreeMap<String, Value>,
    /// 是否失败（失败原因不入数据，只做流程分支用）。
    pub failed: bool,
    /// 若该动作产出了一整屏（`ActionOutcome::Page` / `NoticeThenPage`），
    /// 把**完整的 `PageView`**（含按钮行）原样带过来——`data` 是拍平的，
    /// 会把 `rows` 丢掉（2026-12-30 修：此前 `Call` 的屏幕只显示「正在查询…」）。
    pub screen: Option<sousou_core::view::PageView>,
}

impl PortResult {
    pub fn ok(data: BTreeMap<String, Value>) -> Self {
        Self { data, failed: false, screen: None }
    }

    pub fn with_screen(mut self, page: sousou_core::view::PageView) -> Self {
        self.screen = Some(page);
        self
    }

    pub fn failed() -> Self {
        Self { data: BTreeMap::new(), failed: true, screen: None }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.data.get(key)
    }
}

/// 端口调用的中性上下文（§6 编译期约束 2、§13.2）。
///
/// **从 session 派生**（`user_id` / `chat_id` 是 session 的列，不是 Telegram 对象），
/// 所以端口拿得到「谁在哪个会话里」却拿不到 `Message` / `CallbackQuery`。
/// 每次 `Call` 时由运行时传入，端口自己不持有请求状态。
///
/// 另带**这次命令调用所来自的那条消息的上下文**（2026-12-30 补，TD-021 ⑤）：
/// 群管/搜索等动作要用 `message_id`（删自己那条命令）、`reply_to_*`（回复某条消息当目标）、
/// `command_args`（`/warn 123`、`/s 关键词` 的参数）、`display_name`（结果卡上的昵称）。
/// 这些是**纯值**（数字/字符串），不是 Telegram 对象——仍然满足 §6 约束 2。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PortCtx {
    /// 发起者 Telegram 用户 id（session.user_id）。
    pub user_id: i64,
    /// 会话所在 chat（session.chat_id）——群管类动作靠它定位群。
    pub chat_id: i64,
    /// 是否私聊（`chat_id > 0` 的 Telegram 约定）。
    pub in_private_chat: bool,
    /// 触发这条命令的那条消息 id（`None` = 回调按钮触发，没有消息）。
    pub message_id: Option<i32>,
    /// 被回复消息的 id（`/del` 等「回复某条消息」的命令靠它定位目标）。
    pub reply_to_message_id: Option<i32>,
    /// 被回复消息的发送者 uid（群管动作的「目标用户」）。
    pub reply_to_user_id: Option<i64>,
    /// 发起者展示名（`@username` 或 full name）——结果卡上的 `user_name` / 群标题。
    pub display_name: String,
    /// 斜杠命令后的参数原文（`/warn 123` → `"123"`）；无参数为空串。
    pub command_args: String,
}

impl PortCtx {
    /// 从 session 行派生（唯一来源：session 的列）。
    pub fn from_session(session: &sousou_core::flow::store::FlowSession) -> Self {
        Self {
            user_id: session.user_id,
            chat_id: session.chat_id,
            in_private_chat: session.chat_id > 0,
            ..Default::default()
        }
    }
}

/// 一个可被流程 `Call` 调用的动作端口。
#[async_trait]
pub trait ActionPort: Send + Sync {
    /// 动作 id（`ActionId` 字符串，如 `search.query`）。
    fn action_id(&self) -> &str;
    /// 副作用等级（§6 编译期约束 3）。
    fn effect(&self) -> sousou_core::flow::ActionEffect;
    /// 执行（中性上下文 + 中性入参 → 中性结果）。
    async fn call(&self, ctx: &PortCtx, inputs: &BTreeMap<String, Value>) -> PortResult;
}

/// 端口注册表：按 `action_id` 找端口（流程 `Call` 步用）。
#[derive(Default, Clone)]
pub struct PortRegistry {
    ports: BTreeMap<String, Arc<dyn ActionPort>>,
}

impl PortRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, port: Arc<dyn ActionPort>) {
        self.ports.insert(port.action_id().to_string(), port);
    }

    pub fn get(&self, action_id: &str) -> Option<&Arc<dyn ActionPort>> {
        self.ports.get(action_id)
    }

    pub fn len(&self) -> usize {
        self.ports.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ports.is_empty()
    }
}

/// 假端口：返回预置结果；不碰任何 IO。
#[derive(Debug)]
pub struct FakePort {
    action: String,
    effect: sousou_core::flow::ActionEffect,
    result: PortResult,
}

impl FakePort {
    pub fn new(action: &str, effect: sousou_core::flow::ActionEffect) -> Self {
        Self {
            action: action.to_string(),
            effect,
            result: PortResult::default(),
        }
    }

    pub fn with_data(mut self, key: &str, value: Value) -> Self {
        self.result.data.insert(key.to_string(), value);
        self
    }

    pub fn failing(mut self) -> Self {
        self.result.failed = true;
        self
    }
}

#[async_trait]
impl ActionPort for FakePort {
    fn action_id(&self) -> &str {
        &self.action
    }

    fn effect(&self) -> sousou_core::flow::ActionEffect {
        self.effect
    }

    async fn call(&self, _ctx: &PortCtx, _inputs: &BTreeMap<String, Value>) -> PortResult {
        self.result.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::flow::ActionEffect;

    #[tokio::test]
    async fn fake_port_returns_its_data() {
        let port = FakePort::new("search.query", ActionEffect::Read).with_data("hits", Value::from(3));
        assert_eq!(port.action_id(), "search.query");
        assert_eq!(port.effect(), ActionEffect::Read);
        let out = port.call(&PortCtx::default(), &BTreeMap::new()).await;
        assert_eq!(out.get("hits"), Some(&Value::from(3)));
        assert!(!out.failed);
    }

    /// 2026-12-30（TD-021 ⑤）：`PortCtx` 带消息上下文（纯值，非 Telegram 对象），
    /// `from_session` 只填 session 列、其余默认空。
    #[test]
    fn port_ctx_carries_message_context_values() {
        let c = PortCtx {
            user_id: 7,
            chat_id: -100,
            in_private_chat: false,
            message_id: Some(11),
            reply_to_message_id: Some(9),
            reply_to_user_id: Some(77),
            display_name: "@tester".into(),
            command_args: "123".into(),
        };
        assert_eq!(c.message_id, Some(11));
        assert_eq!(c.reply_to_user_id, Some(77));
        assert_eq!(c.command_args, "123");
        // 从 session 派生的默认：消息上下文为空。
        let s = sousou_core::flow::store::FlowSession {
            id: 1, menu_id: 1, revision_id: 1, user_id: 7, chat_id: -100,
            command: "warn".into(), step_id: String::new(),
            data: serde_json::json!({}), status: "active".into(),
            expires_at: chrono::Utc::now(),
        };
        let d = PortCtx::from_session(&s);
        assert_eq!(d.message_id, None);
        assert_eq!(d.reply_to_message_id, None);
        assert!(d.command_args.is_empty());
        assert!(d.display_name.is_empty());
        assert!(!d.in_private_chat);
    }

    #[tokio::test]
    async fn port_registry_finds_by_action_id() {
        let mut reg = PortRegistry::new();
        reg.register(Arc::new(FakePort::new("report.create", ActionEffect::Write)));
        assert!(reg.get("report.create").is_some());
        assert!(reg.get("nope").is_none());
        assert_eq!(reg.len(), 1);
    }
}
