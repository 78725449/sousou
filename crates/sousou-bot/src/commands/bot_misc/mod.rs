//! 私聊/群杂项命令（`submit` / `cancel`）—— §11 步骤 7。
//!
//! 单步 `Call` + `Done`：`submit` → `submit.create`（多步输入由端口自己处理），
//! `cancel` → `system.cancel_input`（取消当前输入）。
//!
//! 注意：`cancel` 在旧表里**私聊和群各一条**（同 name 不同 scope）。
//! 新引擎按 `(scope, name)` 查（`command_in_scope`），所以这里两条都保留；
//! copies 的 key 用 `scope:name` 避免冲突。

use std::collections::BTreeMap;

use sousou_core::flow::{
    CallStep, CommandCopy, CommandSpec, DoneStep, EntryScope, FlowDef, FlowStep, StepCopy,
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
        name: "submit",
        scope: EntryScope::Bot,
        description: "提交收录",
        action: "submit.create",
        flow: "bot.submit.create.flow",
        prompt: "📥 请输入要提交收录的群或频道。",
    },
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

pub fn commands() -> Vec<CommandSpec> {
    BOT_MISC.iter().map(command_of).collect()
}

pub fn flows() -> Vec<FlowDef> {
    BOT_MISC.iter().map(flow_of).collect()
}

/// copies 的 key 必须唯一（同 name 不同 scope 的 cancel 会冲突）→ 用 `scope:name`。
pub fn copy_key(m: &BotMisc) -> String {
    format!("{}:{}", scope_text(m.scope), m.name)
}

pub fn copies() -> BTreeMap<String, CommandCopy> {
    BOT_MISC.iter().map(|m| (copy_key(m), copy_of(m))).collect()
}
