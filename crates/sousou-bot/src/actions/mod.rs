//! 动作注册表运行时：唯一可执行能力入口。
//!
//! 定义（`ActionDef`）来自 `sousou-core` 冻结契约，执行函数/handler 由各
//! `features/*` 模块在启动时注册；命令与菜单按钮只引用 `ActionId`。

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::Value;
use sousou_core::action::{ActionBindingMode, ActionDef, ContractViolation, PendingActionSession};
use sousou_core::view::PageView;
use sousou_core::ActionId;

pub mod interaction;
pub mod session;

pub use interaction::{InteractionPayload, INTERACTION_TOKEN_TTL_MS};
pub use session::{PendingActionSessions, StoredActionSession};

pub const SESSION_TTL: Duration = Duration::from_secs(600);

/// Runtime value bag for an action invocation. Plain action buttons carry no
/// editor-configured inputs; templates bind fields into this map.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActionInput {
    pub values: BTreeMap<String, Value>,
    pub command_args: Vec<String>,
}

impl ActionInput {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn with(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.values.insert(key.into(), value.into());
        self
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(Value::as_str)
    }

    pub fn i64(&self, key: &str) -> Option<i64> {
        self.values.get(key).and_then(|v| {
            v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.values.get(key).and_then(Value::as_bool)
    }

    pub fn value(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }
}

/// 可选的推广奖励资格端口（依赖 Telegram API 的读取由接入层实现）。
#[async_trait::async_trait]
pub trait RewardCheckPort: Send + Sync {
    async fn user_display_name(&self, uid: i64) -> Option<String>;
    async fn user_bio(&self, uid: i64) -> Option<String>;
    async fn channel_member(&self, channel: &str, uid: i64) -> Option<bool>;
}

/// Telegram/外部群资料的只读投影，供收录动作核验管理员和公开用户名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedChat {
    pub chat_id: i64,
    pub title: String,
    pub username: Option<String>,
    pub is_channel: bool,
    pub member_count: i32,
}

/// 只读群/频道核验端口；TgBot 实现在接入层，动作层不直接接触 Telegram。
#[async_trait::async_trait]
pub trait ChannelOpsPort: Send + Sync {
    async fn inspect_chat(&self, chat_id: i64) -> Option<InspectedChat>;
    async fn resolve_public(&self, username: &str) -> Option<InspectedChat>;
    async fn is_bot_admin(&self, chat_id: i64) -> bool;
    async fn is_user_admin(&self, chat_id: i64, uid: i64) -> bool;
}

/// 一次动作执行的环境。`preview=true` 时 handler 禁止真实写入/支付/外部副作用。
/// Neutral moderation operations used by group-management actions. Telegram
/// integration provides the implementation; feature actions never depend on
/// teloxide message types.
#[async_trait::async_trait]
pub trait GroupModerationPort: Send + Sync {
    async fn is_admin(&self, chat_id: i64, user_id: i64) -> bool;
    async fn delete_message(&self, chat_id: i64, message_id: i32) -> bool;
    async fn mute_member(&self, chat_id: i64, user_id: i64, until_unix: Option<i64>) -> bool;
    async fn ban_member(&self, chat_id: i64, user_id: i64) -> bool;
    async fn unban_member(&self, chat_id: i64, user_id: i64) -> bool;
    async fn kick_member(&self, chat_id: i64, user_id: i64) -> bool;
}

pub struct ActionEnv<'a> {
    /// 能力层契约：动作 handler 只通过 `CapabilityContext` 访问运行时上下文，
    /// 不接触具体的 `BotRuntimeContext` / Telegram endpoint。
    pub ctx: &'a dyn crate::context::CapabilityContext,
    pub uid: i64,
    pub display_name: &'a str,
    pub chat_id: Option<i64>,
    pub in_private_chat: bool,
    pub page_id: Option<&'a str>,
    pub button_id: Option<&'a str>,
    pub origin_page_id: Option<&'a str>,
    pub origin_region_key: Option<&'a str>,
    pub message_id: Option<i32>,
    pub reply_to_message_id: Option<i32>,
    pub reply_to_user_id: Option<i64>,
    pub reward: &'a dyn RewardCheckPort,
    pub channel_ops: Option<&'a dyn ChannelOpsPort>,
    pub moderation: Option<&'a dyn GroupModerationPort>,
}

impl ActionEnv<'_> {
    pub fn preview(&self) -> bool {
        self.ctx.preview()
    }
}

/// 需要用户补充输入时返回的通用提示；流程状态归动作自己的 handler。
#[derive(Debug, Clone)]
pub struct ActionPrompt {
    pub text: String,
    pub session: PendingActionSession,
    pub cancel_label: Option<String>,
}

impl ActionPrompt {
    pub fn new(
        text: impl Into<String>,
        action_id: impl Into<ActionId>,
        step: impl Into<String>,
        partial_inputs: BTreeMap<String, Value>,
    ) -> Self {
        Self {
            text: text.into(),
            session: PendingActionSession {
                action_id: action_id.into(),
                step: step.into(),
                partial_inputs,
                prompt_message_id: 0,
                expires_at_unix_ms: 0,
            },
            cancel_label: Some("取消".into()),
        }
    }

    pub fn without_cancel(mut self) -> Self {
        self.cancel_label = None;
        self
    }

    pub fn with_partial_input(
        mut self,
        key: impl Into<String>,
        value: impl Into<Value>,
    ) -> Self {
        self.session.partial_inputs.insert(key.into(), value.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RefreshScope {
    /// Re-render all body result regions of the origin MenuDoc page; page-level buttons stay.
    Body,
    /// Re-render one variable result region. None means the invoking region.
    Region(Option<String>),
}

#[derive(Debug, Clone)]
pub enum ActionOutcome {
    /// Structured rows for a read/data action (dynamic-variable projection input).
    Data {
        rows: Vec<BTreeMap<String, Value>>,
        /// Inputs for fetching the next page of this result region. Present only
        /// when more rows exist; validated against the producer input schema.
        next_inputs: Option<BTreeMap<String, Value>>,
    },
    /// A URL result (payment checkout, external action result, etc.).
    Url {
        url: String,
        message: Option<String>,
    },
    /// Plain text result (no navigation or side effect).
    Text(String),
    /// 动作自身的动态结果页/交互提示页；静态菜单页由 MenuDoc 渲染。
    Page(PageView),
    Toast { text: String },
    ToastThenPage { text: String, page: PageView },
    EditText(String),
    EditPromptText { prompt_id: i32, text: String },
    /// Send text to a private user; if Telegram refuses, send fallback to the current chat.
    PrivateText { user_id: i64, text: String, fallback: String },
    Prompt(ActionPrompt),
    /// Refresh a result region or the body of the origin MenuDoc page.
    Refresh {
        scope: RefreshScope,
        inputs: BTreeMap<String, Value>,
        text: Option<String>,
    },
    Ack,
}

pub type ActionFuture<'a> = Pin<Box<dyn Future<Output = ActionOutcome> + Send + 'a>>;
pub type ExecuteFn = for<'a> fn(&'a ActionEnv<'a>, ActionInput) -> ActionFuture<'a>;
pub type InputFn =
    for<'a> fn(&'a ActionEnv<'a>, &'a mut PendingActionSession, &'a str) -> ActionFuture<'a>;

pub struct ActionEntry {
    pub def: ActionDef,
    pub execute: ExecuteFn,
    pub input: Option<InputFn>,
}

pub struct ActionRegistry {
    entries: BTreeMap<String, ActionEntry>,
    violations: Vec<ContractViolation>,
}

impl ActionRegistry {
    pub fn new() -> Self {
        Self { entries: BTreeMap::new(), violations: Vec::new() }
    }

    pub fn register(&mut self, def: ActionDef, execute: ExecuteFn) {
        self.register_with_input(def, execute, None);
    }

    pub fn register_with_input(
        &mut self,
        def: ActionDef,
        execute: ExecuteFn,
        input: Option<InputFn>,
    ) {
        let issues = def.validate();
        self.violations.extend(issues.clone());
        if !issues.is_empty() {
            panic!("invalid action definition {}: {:?}", def.id, issues);
        }
        if def.binding_mode == ActionBindingMode::Direct
            && def.input.fields.iter().any(|f| f.required)
            && input.is_none()
        {
            let msg = format!(
                "Direct action {} declares required inputs but has no input handler",
                def.id
            );
            self.violations.push(ContractViolation::new(
                "direct_action_requires_input_handler",
                format!("actions[{}].binding_mode", def.id),
                msg.clone(),
            ));
            panic!("{msg}");
        }
        if self.entries.contains_key(def.id.as_str()) {
            panic!("duplicate action id registered: {}", def.id);
        }
        self.entries.insert(
            def.id.as_str().to_string(),
            ActionEntry { def, execute, input },
        );
    }

    pub fn get(&self, id: &str) -> Option<&ActionEntry> {
        self.entries.get(id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub fn defs(&self) -> Vec<ActionDef> {
        self.entries.values().map(|e| e.def.clone()).collect()
    }

    pub fn action_ids(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }

    pub fn violations(&self) -> &[ContractViolation] {
        &self.violations
    }

    pub async fn execute(
        &self,
        id: &str,
        env: &ActionEnv<'_>,
        input: ActionInput,
    ) -> ActionOutcome {
        let Some(entry) = self.entries.get(id) else {
            return ActionOutcome::Toast {
                text: format!("动作不可用：{id}"),
            };
        };
        (entry.execute)(env, input).await
    }

    pub async fn handle_input(
        &self,
        env: &ActionEnv<'_>,
        session: &mut PendingActionSession,
        text: &str,
    ) -> ActionOutcome {
        let Some(entry) = self.entries.get(session.action_id.as_str()) else {
            return ActionOutcome::Toast {
                text: "该输入流程已失效，请重新点击按钮。".into(),
            };
        };
        if let Some(handler) = entry.input {
            handler(env, session, text).await
        } else if env.preview() {
            ActionOutcome::Toast { text: format!("预览：动作 {} 不接受输入", session.action_id) }
        } else {
            ActionOutcome::Toast { text: "该动作不支持继续输入。".into() }
        }
    }
}

impl Default for ActionRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// 进程内唯一动作注册表。启动初始化时由各 feature 注册，重复 id 立即报错。
pub fn registry() -> &'static Arc<ActionRegistry> {
    static REGISTRY: OnceLock<Arc<ActionRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut reg = ActionRegistry::new();
        crate::features::register_all(&mut reg);
        Arc::new(reg)
    })
}

/// 供测试/工具使用：不依赖 OnceLock 的新注册表。
pub fn build_registry() -> ActionRegistry {
    let mut reg = ActionRegistry::new();
    crate::features::register_all(&mut reg);
    reg
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::action::{
        ActionEffect, ActionInputSchema, ActionOutputContract,
    };

    fn noop<'a>(_env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
        Box::pin(async { ActionOutcome::Ack })
    }

    fn def(id: &str) -> ActionDef {
        ActionDef {
            id: ActionId::new(id),
            title: "测试动作".into(),
            description: String::new(),
            input: ActionInputSchema::default(),
            output: ActionOutputContract::default(),
            effect: ActionEffect::Read,
            binding_mode: ActionBindingMode::Direct,
        }
    }

    #[test]
    fn duplicate_action_id_is_rejected_at_registration() {
        let mut registry = ActionRegistry::new();
        registry.register(def("test.same"), noop);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            registry.register(def("test.same"), noop);
        }));
        assert!(result.is_err());
        assert_eq!(registry.action_ids(), vec!["test.same".to_string()]);
    }

    #[test]
    fn built_registry_contains_wallet_and_system_actions() {
        let registry = build_registry();
        for id in [
            "wallet.recharge.options",
            "wallet.recharge.create_order",
            "wallet.withdraw.request",
            "system.cancel_input",
        ] {
            assert!(registry.contains(id), "missing {id}");
        }
        assert!(registry.violations().is_empty());
        let mut ids = registry.action_ids();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), registry.action_ids().len());
    }
}
