//! 群成员命令（`verify` / `mygroup` / `search`）—— §11 步骤 7。
//!
//! 单步 `Call`（群成员/搜索动作）+ `Done`；`search` 带别名 `s` / `so`。

use std::collections::BTreeMap;

use sousou_core::flow::{
    CallStep, CommandCopy, CommandSpec, DoneStep, EntryScope, FlowDef, FlowStep, StepCopy,
};

pub struct GroupMember {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub description: &'static str,
    pub action: &'static str,
    pub prompt: &'static str,
    /// flow id（字面量；守卫 5/6 扫它）。
    pub flow: &'static str,
}

/// 3 条（与旧 `commands/mod.rs` 的 `group.member.*` / `search.query` 对应）。
pub const GROUP_MEMBER: &[GroupMember] = &[
    GroupMember {
        name: "verify",
        aliases: &[],
        description: "群内验证",
        action: "group.member.verify",
        flow: "group.member.verify.flow",
        prompt: "🛡 请按提示完成群内验证。",
    },
    GroupMember {
        name: "mygroup",
        aliases: &[],
        description: "本群资料",
        action: "group.member.mygroup",
        flow: "group.member.mygroup.flow",
        prompt: "📋 正在查看本群资料…",
    },
    GroupMember {
        name: "search",
        aliases: &["s", "so"],
        description: "群内搜索",
        action: "search.query",
        flow: "search.query.flow",
        prompt: "🔍 请输入要搜索的关键词。",
    },
];

pub fn command_of(m: &GroupMember) -> CommandSpec {
    CommandSpec {
        name: m.name.into(),
        aliases: m.aliases.iter().map(|a| (*a).to_string()).collect(),
        scope: EntryScope::Group,
        admin_only: false,
        description: m.description.into(),
        flow: m.flow.into(),
    }
}

pub fn flow_of(m: &GroupMember) -> FlowDef {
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

pub fn copy_of(m: &GroupMember) -> CommandCopy {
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
    GROUP_MEMBER.iter().map(command_of).collect()
}

pub fn flows() -> Vec<FlowDef> {
    GROUP_MEMBER.iter().map(flow_of).collect()
}

pub fn copies() -> BTreeMap<String, CommandCopy> {
    GROUP_MEMBER
        .iter()
        .map(|m| (format!("group:{}", m.name), copy_of(m)))
        .collect()
}
