//! 群管命令（`warn` / `unwarn` / `warns` / `mute` / `unmute` / `ban` / `unban` / `kick` / `del`）
//! —— docs/command-subject-contract.md §11 步骤 7「把其余命令一条条加完」。
//!
//! 每条命令都是「单步 `Call`（群管端口动作）+ `Done`」：流程骨架几乎一样，
//! 差别只在 action id、scope、admin_only 与默认文案。

use std::collections::BTreeMap;

use sousou_core::flow::{
    CallStep, CommandCopy, CommandSpec, DoneStep, EntryScope, FlowDef, FlowStep, StepCopy,
};

/// 一条群管命令的静态描述（数据表，减少 9 段复制）。
pub struct GroupModeration {
    pub name: &'static str,
    pub description: &'static str,
    pub admin_only: bool,
    pub action: &'static str,
    pub prompt: &'static str,
    /// flow id（字面量；守卫 5/6 扫它）。
    pub flow: &'static str,
}

/// 群管 9 条（与旧 `commands/mod.rs` 的 `group.moderation.*` 一一对应）。
pub const GROUP_MODERATION: &[GroupModeration] = &[
    GroupModeration {
        name: "warn",
        description: "警告成员",
        admin_only: true,
        action: "group.moderation.warn",
        flow: "group.moderation.warn",
        prompt: "⚠️ 请指定要警告的成员（回复其消息或发送 @用户名）。",
    },
    GroupModeration {
        name: "unwarn",
        description: "清除警告",
        admin_only: true,
        action: "group.moderation.unwarn",
        flow: "group.moderation.unwarn",
        prompt: "✅ 请指定要清除警告的成员。",
    },
    GroupModeration {
        name: "warns",
        description: "警告次数",
        admin_only: false,
        action: "group.moderation.warns",
        flow: "group.moderation.warns",
        prompt: "📋 请指定要查看警告次数的成员。",
    },
    GroupModeration {
        name: "mute",
        description: "禁言成员",
        admin_only: true,
        action: "group.moderation.mute",
        flow: "group.moderation.mute",
        prompt: "🔇 请指定要禁言的成员。",
    },
    GroupModeration {
        name: "unmute",
        description: "解除禁言",
        admin_only: true,
        action: "group.moderation.unmute",
        flow: "group.moderation.unmute",
        prompt: "🔊 请指定要解除禁言的成员。",
    },
    GroupModeration {
        name: "ban",
        description: "封禁成员",
        admin_only: true,
        action: "group.moderation.ban",
        flow: "group.moderation.ban",
        prompt: "🚫 请指定要封禁的成员。",
    },
    GroupModeration {
        name: "unban",
        description: "解封成员",
        admin_only: true,
        action: "group.moderation.unban",
        flow: "group.moderation.unban",
        prompt: "♻️ 请指定要解封的成员。",
    },
    GroupModeration {
        name: "kick",
        description: "踢出成员",
        admin_only: true,
        action: "group.moderation.kick",
        flow: "group.moderation.kick",
        prompt: "👢 请指定要踢出的成员。",
    },
    GroupModeration {
        name: "del",
        description: "删除回复消息",
        admin_only: true,
        action: "group.moderation.delete",
        flow: "group.moderation.delete",
        prompt: "🧹 请回复要删除的那条消息。",
    },
];

/// 该条群管命令的 `CommandSpec`。
pub fn command_of(m: &GroupModeration) -> CommandSpec {
    CommandSpec {
        name: m.name.into(),
        aliases: vec![],
        scope: EntryScope::Group,
        admin_only: m.admin_only,
        description: m.description.into(),
        flow: m.flow.into(),
    }
}

/// 单步 `Call`（群管动作）→ `Done`。
pub fn flow_of(m: &GroupModeration) -> FlowDef {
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

/// 默认文案：description / entry_hint / 两步 step。
pub fn copy_of(m: &GroupModeration) -> CommandCopy {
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

/// 9 条命令的声明（注册表 `commands()` 用）。
pub fn commands() -> Vec<CommandSpec> {
    GROUP_MODERATION.iter().map(command_of).collect()
}

/// 9 条流程骨架（注册表 `flows()` 用）。
pub fn flows() -> Vec<FlowDef> {
    GROUP_MODERATION.iter().map(flow_of).collect()
}

/// 9 份默认文案（注册表 `copies()` 用）。
pub fn copies() -> BTreeMap<String, CommandCopy> {
    // key 用 `scope:name`（与 engine.copy_for_in_scope 一致）。
    GROUP_MODERATION
        .iter()
        .map(|m| (format!("group:{}", m.name), copy_of(m)))
        .collect()
}
