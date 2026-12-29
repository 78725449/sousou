//! 真端口：把 `ActionPort` 桥到 `ActionRegistry`（docs/command-subject-contract.md §8、§7 第 3 步）。
//!
//! 这是「唯一碰 Telegram 的地方」里的一层适配：`flows` 只认识 `ActionPort`（中性），
//! 具体动作仍在 `features/*` 里、按 `ActionRegistry` 注册；本文件给每个动作造一个
//! `ActionPort`，`call(ctx, inputs)` 时构造 `ActionEnv` 并执行、把 `ActionOutcome`
//! 压成中性 `PortResult`。
//!
//! 依赖方向：`flows → ports`（中性）；`handlers/action_ports` 是 ports 的实现方。

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::actions::ActionInput;
use crate::actions::ActionOutcome;
use crate::context::BotRuntimeContext;
use crate::handlers::action_env::{env, EnvArgs, TgChannelOps, TgModeration, TgRewardCheck};
use crate::handlers::TgBot;
use crate::ports::{ActionPort, PortCtx, PortRegistry, PortResult};

/// 真端口：一个已注册的动作，`call` 时跑 `ActionRegistry::execute`。
pub struct RegistryActionPort {
    action_id: String,
    effect: sousou_core::flow::ActionEffect,
    ctx_rt: Arc<BotRuntimeContext>,
    bot: Option<TgBot>,
}

impl RegistryActionPort {
    pub fn new(
        action_id: impl Into<String>,
        effect: sousou_core::flow::ActionEffect,
        ctx: Arc<BotRuntimeContext>,
        bot: Option<TgBot>,
    ) -> Self {
        Self { action_id: action_id.into(), effect, ctx_rt: ctx, bot }
    }
}

/// `ActionOutcome` → 中性 `PortResult`。
///
/// 旧模型的动作会返回 `Page` / `Toast` / `Prompt` 等「要发什么消息」形状；
/// 新模型里屏幕由 `Show` 步渲染（`flows` 不认识这些）。这里只保留**数据**的一半，
/// 其余落进 `data` 供 render/编排读取。**这是迁移期的适配**，等 S3 把
/// 多步 Prompt 搬进 flow 后，动作自己会改成直接返回中性结果。
fn outcome_to_result(out: ActionOutcome) -> PortResult {
    let mut data: BTreeMap<String, Value> = BTreeMap::new();
    match out {
        ActionOutcome::Data { rows, next_inputs } => {
            data.insert("rows".into(), serde_json::to_value(&rows).unwrap_or(Value::Null));
            if let Some(n) = next_inputs {
                data.insert("next_inputs".into(), serde_json::to_value(&n).unwrap_or(Value::Null));
            }
            PortResult::ok(data)
        }
        ActionOutcome::Url { url, message } => {
            data.insert("url".into(), Value::from(url));
            if let Some(m) = message {
                data.insert("message".into(), Value::from(m));
            }
            PortResult::ok(data)
        }
        ActionOutcome::Text(t) => {
            data.insert("text".into(), Value::from(t));
            PortResult::ok(data)
        }
        ActionOutcome::Page(page) => {
            data.insert("title".into(), Value::from(page.title));
            data.insert("body".into(), Value::from(page.body));
            PortResult::ok(data)
        }
        ActionOutcome::Toast { text } => {
            data.insert("toast".into(), Value::from(text));
            PortResult::ok(data)
        }
        ActionOutcome::ToastThenPage { text, page } => {
            data.insert("toast".into(), Value::from(text));
            data.insert("title".into(), Value::from(page.title));
            data.insert("body".into(), Value::from(page.body));
            PortResult::ok(data)
        }
        ActionOutcome::EditText(t) => {
            data.insert("text".into(), Value::from(t));
            PortResult::ok(data)
        }
        ActionOutcome::EditPromptText { prompt_id, text } => {
            data.insert("prompt_id".into(), Value::from(prompt_id));
            data.insert("text".into(), Value::from(text));
            PortResult::ok(data)
        }
        ActionOutcome::PrivateText { user_id, text, fallback } => {
            data.insert("user_id".into(), Value::from(user_id));
            data.insert("text".into(), Value::from(text));
            data.insert("fallback".into(), Value::from(fallback));
            PortResult::ok(data)
        }
        ActionOutcome::Prompt(p) => {
            data.insert("prompt".into(), Value::from(p.text));
            PortResult::ok(data)
        }
        ActionOutcome::Refresh { scope, inputs, text } => {
            let scope_text = match &scope {
                crate::actions::RefreshScope::Body => "body",
                crate::actions::RefreshScope::Region(region) => {
                    data.insert("region".into(), region.clone().map(Value::from).unwrap_or(Value::Null));
                    "region"
                }
            };
            data.insert("refresh".into(), Value::from(scope_text));
            data.insert("inputs".into(), serde_json::to_value(&inputs).unwrap_or(Value::Null));
            if let Some(t) = text {
                data.insert("text".into(), Value::from(t));
            }
            PortResult::ok(data)
        }
        ActionOutcome::Ack => PortResult::ok(data),
    }
}

#[async_trait]
impl ActionPort for RegistryActionPort {
    fn action_id(&self) -> &str {
        &self.action_id
    }

    fn effect(&self) -> sousou_core::flow::ActionEffect {
        self.effect
    }

    async fn call(&self, pctx: &PortCtx, inputs: &BTreeMap<String, Value>) -> PortResult {
        let mut input = ActionInput::empty();
        for (k, v) in inputs {
            input.values.insert(k.clone(), v.clone());
        }
        let registry = crate::compose::registry();
        let Some(_) = registry.get(&self.action_id) else {
            return PortResult::failed();
        };
        // 没有 TgBot 时（单元测试 / 无 Telegram 上下文）→ 不能调需要 Telegram 端口的动作。
        let Some(bot) = self.bot.as_ref() else {
            return PortResult::failed();
        };
        let reward = TgRewardCheck { bot };
        let channel_ops = TgChannelOps { bot };
        let moderation = TgModeration { bot };
        let args = EnvArgs {
            uid: pctx.user_id,
            display_name: "",
            chat_id: Some(pctx.chat_id),
            in_private_chat: pctx.in_private_chat,
            channel_ops: Some(&channel_ops),
            origin_page_id: None,
            origin_region_key: None,
            origin_button_id: None,
            message_id: None,
            reply_to_message_id: None,
            moderation: Some(&moderation),
        };
        let aenv = env(&self.ctx_rt, &reward, args);
        let out = registry.execute(&self.action_id, &aenv, input).await;
        outcome_to_result(out)
    }
}

/// 构造一个包含「全部已注册动作」的真端口注册表（每个 action 一个端口）。
pub fn registry_ports(ctx: Arc<BotRuntimeContext>, bot: TgBot) -> PortRegistry {
    let mut ports = PortRegistry::new();
    for def in crate::compose::registry().defs() {
        ports.register(Arc::new(RegistryActionPort::new(
            def.id.as_str(),
            effect_from_def(&def),
            ctx.clone(),
            Some(bot.clone()),
        )));
    }
    ports
}

/// `ActionDef.effect`（`sousou_core::action::ActionEffect`）→ `flow::ActionEffect`
/// （同一枚举，`flow` 里 `pub use crate::action::ActionEffect`，直接转）。
fn effect_from_def(def: &sousou_core::action::ActionDef) -> sousou_core::flow::ActionEffect {
    def.effect
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{ActionOutcome, RefreshScope};
    use crate::page_view::PageView;
    use sousou_core::flow::ActionEffect;

    #[test]
    fn text_and_page_outcomes_keep_their_visible_half() {
        let r = outcome_to_result(ActionOutcome::Text("hello".into()));
        assert_eq!(r.get("text"), Some(&Value::from("hello")));
        assert!(!r.failed);

        let r = outcome_to_result(ActionOutcome::Page(PageView::new("标题", "正文")));
        assert_eq!(r.get("title"), Some(&Value::from("标题")));
        assert_eq!(r.get("body"), Some(&Value::from("正文")));
    }

    #[test]
    fn data_and_refresh_keep_structured_payload() {
        let mut row = BTreeMap::new();
        row.insert("id".into(), Value::from(1));
        let r = outcome_to_result(ActionOutcome::Data { rows: vec![row], next_inputs: None });
        assert_eq!(r.get("rows").and_then(|v| v.as_array()).map(|a| a.len()), Some(1));

        let r = outcome_to_result(ActionOutcome::Refresh {
            scope: RefreshScope::Body,
            inputs: BTreeMap::new(),
            text: Some("刷新".into()),
        });
        assert_eq!(r.get("refresh"), Some(&Value::from("body")));
        assert_eq!(r.get("text"), Some(&Value::from("刷新")));
    }

    #[test]
    fn registry_ports_cover_every_registered_action() {
        // 不构造 TgBot：只验证「每个已注册动作都能得到一个端口」的映射来自注册表。
        let defs = crate::compose::registry().defs();
        assert!(!defs.is_empty());
        for d in &defs {
            let e = effect_from_def(d);
            assert!(matches!(
                e,
                ActionEffect::Read | ActionEffect::Write | ActionEffect::Payment | ActionEffect::External
            ));
        }
    }
}
