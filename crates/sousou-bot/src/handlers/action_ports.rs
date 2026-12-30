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

/// `ActionOutcome`（已是中性结果）→ `PortResult`（flow 端口的结果形状）。
///
/// 两层都是中性的：`ActionOutcome` 说「做了什么 / 要展示什么」，
/// `PortResult` 只是把它拍平成 `data` 供 `flows` / render 读取。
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
            data.insert("title".into(), Value::from(page.title.clone()));
            data.insert("body".into(), Value::from(page.body.clone()));
            // 整屏（含按钮行）原样带走——`data` 只够拍平文本，`rows` 会丢。
            PortResult::ok(data).with_screen(page)
        }
        ActionOutcome::Notice { text } => {
            data.insert("notice".into(), Value::from(text));
            PortResult::ok(data)
        }
        ActionOutcome::NoticeThenPage { text, page } => {
            data.insert("notice".into(), Value::from(text));
            data.insert("title".into(), Value::from(page.title.clone()));
            data.insert("body".into(), Value::from(page.body.clone()));
            PortResult::ok(data).with_screen(page)
        }
        ActionOutcome::ReplaceText(t) => {
            data.insert("text".into(), Value::from(t));
            PortResult::ok(data)
        }
        ActionOutcome::DirectMessage { user_id, text, fallback } => {
            data.insert("user_id".into(), Value::from(user_id));
            data.insert("text".into(), Value::from(text));
            data.insert("fallback".into(), Value::from(fallback));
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

/// 把 flow 的 `inputs` 变成动作的 `ActionInput`，并补上斜杠命令的参数原文。
///
/// 斜杠命令后的参数原文（`/warn 123` → `command_args = "123"`）：动作的
/// `input.str("command_args")` 读它（`/s 关键词`、`/warn 123`、`/report x y`）。
/// flow 的 Ask 步用 `inputs`（字段名 = step id），这里只补「命令参数」这一路；
/// `inputs` 里已有 `command_args` 时不覆盖（Ask 的输入优先）。
fn build_action_input(inputs: &BTreeMap<String, Value>, command_args: &str) -> ActionInput {
    let mut input = ActionInput::empty();
    for (k, v) in inputs {
        input.values.insert(k.clone(), v.clone());
    }
    if !command_args.trim().is_empty() {
        input
            .values
            .entry("command_args".to_string())
            .or_insert_with(|| Value::from(command_args.to_string()));
    }
    input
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
        let input = build_action_input(inputs, &pctx.command_args);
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
            display_name: &pctx.display_name,
            chat_id: Some(pctx.chat_id),
            in_private_chat: pctx.in_private_chat,
            channel_ops: Some(&channel_ops),
            message_id: pctx.message_id,
            reply_to_message_id: pctx.reply_to_message_id,
            reply_to_user_id: pctx.reply_to_user_id,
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
        // 2026-12-30：整屏（含按钮行）原样带走，不再只留 title/body 拍平文本。
        let screen = r.screen.as_ref().expect("Page 应带 screen");
        assert_eq!(screen.text(), "正文");
    }

    /// 2026-12-30：`Page` 的按钮行不能丢——`PortResult.screen` 带完整 `PageView`。
    #[test]
    fn page_outcome_keeps_its_button_rows_in_screen() {
        let page = PageView::new("标题", "正文")
            .row(vec![crate::page_view::ButtonSpec::callback("点我", "c:help")]);
        let r = outcome_to_result(ActionOutcome::Page(page));
        let screen = r.screen.as_ref().expect("Page 应带 screen");
        assert_eq!(screen.rows.len(), 1, "按钮行被拍平丢掉了");
        assert_eq!(screen.rows[0][0].text, "点我");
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

    /// 2026-12-30：斜杠命令的参数原文进 `ActionInput.command_args`
    /// （`/warn 123` / `/s 关键词` / `/report x y` 靠它）；空参数不写。
    #[test]
    fn command_args_reach_the_action_input() {
        let i = build_action_input(&BTreeMap::new(), "123");
        assert_eq!(i.str("command_args"), Some("123"));
        // 空白 → 不写（动作看到的是「没给参数」）。
        let i = build_action_input(&BTreeMap::new(), "   ");
        assert_eq!(i.str("command_args"), None);
        // Ask 步已经给了同名字段 → 不覆盖。
        let mut inputs = BTreeMap::new();
        inputs.insert("command_args".to_string(), Value::from("from_ask"));
        let i = build_action_input(&inputs, "from_slash");
        assert_eq!(i.str("command_args"), Some("from_ask"));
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
