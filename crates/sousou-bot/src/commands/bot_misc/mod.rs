//! 私聊/群杂项命令（`submit` / `cancel`）—— §11 步骤 7（S3 已把 submit 的输入搬进 flow）。
//!
//! - `submit`：`Ask(target)` → `Call(submit.create)` → `Done`（输入由 **flow** 的 Ask 步收，
//!   不再靠动作自己 `Prompt`；这是 §13 会话只走 Session 的要求）。
//! - `cancel`：`Call(system.cancel_input)` → `Done`（取消当前输入）。
//!
//! 注意：`cancel` 在旧表里**私聊和群各一条**（同 name 不同 scope）。
//! 新引擎按 `(scope, name)` 查（`command_in_scope`），所以这里两条都保留；
//! copies 的 key 用 `scope:name` 避免冲突。

use std::collections::BTreeMap;

use sousou_core::flow::{
    AskStep, CallStep, CommandCopy, CommandSpec, DoneStep, EntryScope, FlowDef, FlowStep, StepCopy,
};

pub struct BotMisc {
    pub name: &'static str,
    pub scope: EntryScope,
    pub description: &'static str,
    pub action: &'static str,
    pub prompt: &'static str,
    /// flow id（字面量；守卫 5/6 扫它）。
    pub flow: &'static str,
}

pub const BOT_MISC: &[BotMisc] = &[
    BotMisc {
        name: "cancel",
        scope: EntryScope::Bot,
        description: "取消当前输入",
        action: "system.cancel_input",
        flow: "bot.system.cancel_input.flow",
        prompt: "已取消当前输入。",
    },
    BotMisc {
        name: "cancel",
        scope: EntryScope::Group,
        description: "取消当前输入",
        action: "system.cancel_input",
        flow: "group.system.cancel_input.flow",
        prompt: "已取消当前输入。",
    },
];

fn scope_text(scope: EntryScope) -> &'static str {
    match scope {
        EntryScope::Bot => "bot",
        EntryScope::Group => "group",
        EntryScope::Channel => "channel",
    }
}

pub fn command_of(m: &BotMisc) -> CommandSpec {
    CommandSpec {
        name: m.name.into(),
        aliases: vec![],
        scope: m.scope,
        admin_only: false,
        description: m.description.into(),
        flow: m.flow.into(),
    }
}

pub fn flow_of(m: &BotMisc) -> FlowDef {
    let call_id = m.action.rsplit('.').next().unwrap_or("op").to_string();
    FlowDef {
        id: m.flow.into(),
        steps: vec![
            FlowStep::Call(CallStep {
                id: call_id,
                action: m.action.into(),
                next: Some("done".into()),
            }),
            FlowStep::Done(DoneStep { id: "done".into() }),
        ],
    }
}

pub fn copy_of(m: &BotMisc) -> CommandCopy {
    let call_id = m.action.rsplit('.').next().unwrap_or("op").to_string();
    let mut steps = BTreeMap::new();
    steps.insert(
        call_id,
        StepCopy {
            title: m.description.into(),
            prompt: m.prompt.into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    steps.insert(
        "done".to_string(),
        StepCopy {
            title: "完成".into(),
            prompt: "✅ 已完成。".into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    CommandCopy {
        description: m.description.into(),
        entry_hint: String::new(),
        steps,
        buttons: BTreeMap::new(),
    }
}

/// `/submit` 的命令声明（`scope = Bot`）。
pub fn submit_command() -> CommandSpec {
    CommandSpec {
        name: "submit".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "提交收录".into(),
        flow: "bot.submit.create.flow".into(),
    }
}

/// `/submit` 的流程（§9：命令 + 流程；多步输入迁到 step 声明）：
/// `Ask(target)` → `Call(submit.create)` → `Done`。
pub fn submit_flow() -> FlowDef {
    FlowDef {
        id: "bot.submit.create.flow".into(),
        steps: vec![
            FlowStep::Ask(AskStep { id: "target".into(), next: Some("create".into()) }),
            FlowStep::Call(CallStep {
                id: "create".into(),
                action: "submit.create".into(),
                next: Some("done".into()),
            }),
            FlowStep::Done(DoneStep { id: "done".into() }),
        ],
    }
}

/// `/submit` 的默认文案。
pub fn submit_copy() -> CommandCopy {
    let mut steps = BTreeMap::new();
    steps.insert(
        "target".to_string(),
        StepCopy {
            title: "提交收录".into(),
            prompt: "📥 请发送要收录的群组/频道 <code>@username</code> 或 <code>https://t.me/...</code>；发送 /cancel 取消。".into(),
            placeholder: "@username".into(),
            hint: String::new(),
        },
    );
    steps.insert(
        "create".to_string(),
        StepCopy {
            title: "提交收录".into(),
            prompt: "正在提交收录…".into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    steps.insert(
        "done".to_string(),
        StepCopy {
            title: "完成".into(),
            prompt: "✅ 已提交。".into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    CommandCopy {
        description: "提交收录".into(),
        entry_hint: "提交一个群/频道收录申请".into(),
        steps,
        buttons: BTreeMap::new(),
    }
}

pub fn commands() -> Vec<CommandSpec> {
    let mut out: Vec<CommandSpec> = vec![submit_command()];
    out.extend(BOT_MISC.iter().map(command_of));
    out
}

pub fn flows() -> Vec<FlowDef> {
    let mut out: Vec<FlowDef> = vec![submit_flow()];
    out.extend(BOT_MISC.iter().map(flow_of));
    out
}

/// copies 的 key 必须唯一（同 name 不同 scope 的 cancel 会冲突）→ 用 `scope:name`。
pub fn copy_key(m: &BotMisc) -> String {
    format!("{}:{}", scope_text(m.scope), m.name)
}

pub fn copies() -> BTreeMap<String, CommandCopy> {
    let mut out: BTreeMap<String, CommandCopy> = BTreeMap::new();
    out.insert("bot:submit".into(), submit_copy());
    out.extend(BOT_MISC.iter().map(|m| (copy_key(m), copy_of(m))));
    out
}
