//! 窄端口（docs/command-subject-contract.md §8、§6 编译期约束 2）。
//!
//! 流程只通过这些中性端口拿依赖：**拿不到 Telegram 对象**（没有 `Message` /
//! `CallbackQuery` / `chat_id` / `message_id`）。
//!
//! 地基阶段只放**假端口**（测试用）+ 端口 trait 的最小形状。

use std::collections::BTreeMap;

use serde_json::Value;

/// 动作执行结果（中性）：只表达「做了什么」，不表达「发什么消息」。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PortResult {
    /// 结果数据（读类动作的返回值；写给 render 层去展示）。
    pub data: BTreeMap<String, Value>,
}

/// 一个可被流程 `Call` 调用的动作端口。
///
/// 真实实现（storage / search / payment）在后续步骤接入；地基阶段用 `FakePort`。
pub trait ActionPort: Send + Sync {
    /// 动作 id（`ActionId` 字符串，如 `search.query`）。
    fn action_id(&self) -> &str;
    /// 副作用等级（§6 编译期约束 3）。
    fn effect(&self) -> sousou_core::flow::FlowEffect;
    /// 执行（中性入参 → 中性结果）。
    fn call(&self, inputs: &BTreeMap<String, Value>) -> PortResult;
}

/// 假端口：记录调用、返回预置结果；不碰任何 IO。
#[derive(Debug)]
pub struct FakePort {
    action: String,
    effect: sousou_core::flow::FlowEffect,
    result: PortResult,
}

impl FakePort {
    pub fn new(action: &str, effect: sousou_core::flow::FlowEffect) -> Self {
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
}

impl ActionPort for FakePort {
    fn action_id(&self) -> &str {
        &self.action
    }

    fn effect(&self) -> sousou_core::flow::FlowEffect {
        self.effect
    }

    fn call(&self, _inputs: &BTreeMap<String, Value>) -> PortResult {
        self.result.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::flow::FlowEffect;

    #[test]
    fn fake_port_returns_its_data() {
        let port = FakePort::new("search.query", FlowEffect::Read).with_data("hits", Value::from(3));
        assert_eq!(port.action_id(), "search.query");
        assert_eq!(port.effect(), FlowEffect::Read);
        let out = port.call(&BTreeMap::new());
        assert_eq!(out.data.get("hits"), Some(&Value::from(3)));
    }
}
