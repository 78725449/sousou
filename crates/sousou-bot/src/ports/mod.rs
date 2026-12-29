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
}

impl PortResult {
    pub fn ok(data: BTreeMap<String, Value>) -> Self {
        Self { data, failed: false }
    }

    pub fn failed() -> Self {
        Self { data: BTreeMap::new(), failed: true }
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PortCtx {
    /// 发起者 Telegram 用户 id（session.user_id）。
    pub user_id: i64,
    /// 会话所在 chat（session.chat_id）——群管类动作靠它定位群。
    pub chat_id: i64,
    /// 是否私聊（`chat_id > 0` 的 Telegram 约定）。
    pub in_private_chat: bool,
}

impl PortCtx {
    /// 从 session 行派生（唯一来源：session 的列）。
    pub fn from_session(session: &sousou_core::flow::store::FlowSession) -> Self {
        Self {
            user_id: session.user_id,
            chat_id: session.chat_id,
            in_private_chat: session.chat_id > 0,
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

    #[tokio::test]
    async fn port_registry_finds_by_action_id() {
        let mut reg = PortRegistry::new();
        reg.register(Arc::new(FakePort::new("report.create", ActionEffect::Write)));
        assert!(reg.get("report.create").is_some());
        assert!(reg.get("nope").is_none());
        assert_eq!(reg.len(), 1);
    }
}
