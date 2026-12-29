//! 命令注册表（唯一实现）：命令只声明路由目标，不承载业务实现。
//!
//! 编排器只读取 `kind = menu` 的命令进入左列；`flow` / `utility` 命令由运行时
//! 直接路由到动作。所有命令来自本文件，不再从能力清单聚合。

// 新模型（「命令是主体」）的命令注册表：一条一条加（§11 步骤 3 起）。
pub mod registry;
pub mod help;
pub mod report;
pub mod ads_order;
pub mod group_moderation;
pub mod group_member;
pub mod bot_misc;
pub mod bot_pages;
pub mod withdraw;
pub mod clone;

use std::sync::OnceLock;
use sousou_core::action::{CommandKind, EntryScope, EntryTarget, EntrypointSpec};
use sousou_core::ids::{ActionId, PageId};
use teloxide::types::BotCommand;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandScope { Private, GroupMember, GroupAdmin, Channel }

#[derive(Debug, Clone)]
pub struct CommandSpec { pub spec: EntrypointSpec, pub scope: CommandScope }
impl CommandSpec {
    pub fn name(&self) -> &str { &self.spec.command }
    pub fn description(&self) -> &str { &self.spec.title }
    pub fn kind(&self) -> CommandKind { self.spec.kind }
    pub fn target(&self) -> &EntryTarget { &self.spec.target }
    pub fn published(&self) -> bool { self.spec.published }
}
fn ep(command: &str, title: &str, scope: EntryScope, kind: CommandKind, admin_only: bool, order: u32, target: EntryTarget) -> EntrypointSpec {
    EntrypointSpec { command: command.into(), title: title.into(), scope, kind, admin_only, published: true, order, aliases: Vec::new(), target }
}
fn ep_aliases(mut spec: EntrypointSpec, aliases: &[&str]) -> EntrypointSpec {
    spec.aliases = aliases.iter().map(|a| (*a).to_string()).collect();
    spec
}
fn page(id: &str) -> EntryTarget { EntryTarget::Page { page_id: PageId::new(id) } }
fn action(id: &str) -> EntryTarget { EntryTarget::Action { action_id: ActionId::new(id) } }

pub fn entrypoints() -> Vec<EntrypointSpec> {
    vec![
        ep("start", "start", EntryScope::Bot, CommandKind::Menu, false, 0, page("cmd:bot:start")),
        ep("help", "help", EntryScope::Bot, CommandKind::Menu, false, 10, page("cmd:bot:help")),
        ep("hotkeys", "hotkeys", EntryScope::Bot, CommandKind::Menu, false, 20, page("cmd:bot:hotkeys")),
        ep("rank", "rank", EntryScope::Bot, CommandKind::Menu, false, 30, page("cmd:bot:rank")),
        ep("key", "key", EntryScope::Bot, CommandKind::Menu, false, 40, page("cmd:bot:key")),
        ep("invite", "invite", EntryScope::Bot, CommandKind::Menu, false, 50, page("cmd:bot:invite")),
        ep("recharge", "recharge", EntryScope::Bot, CommandKind::Menu, false, 60, page("cmd:bot:recharge")),
        ep("privacy", "privacy", EntryScope::Bot, CommandKind::Menu, false, 70, page("cmd:bot:privacy")),
        ep("submit", "提交收录", EntryScope::Bot, CommandKind::Flow, false, 100, action("submit.create")),
        ep("report", "举报", EntryScope::Bot, CommandKind::Flow, false, 110, action("report.create")),
        ep("cancel", "取消当前输入", EntryScope::Bot, CommandKind::Utility, false, 120, action("system.cancel_input")),
        ep("config", "群设置", EntryScope::Group, CommandKind::Menu, true, 10, page("cmd:group:config")),
        ep("warn", "警告成员", EntryScope::Group, CommandKind::Utility, true, 20, action("group.moderation.warn")),
        ep("unwarn", "清除警告", EntryScope::Group, CommandKind::Utility, true, 21, action("group.moderation.unwarn")),
        ep("warns", "警告次数", EntryScope::Group, CommandKind::Utility, false, 22, action("group.moderation.warns")),
        ep("mute", "禁言成员", EntryScope::Group, CommandKind::Utility, true, 23, action("group.moderation.mute")),
        ep("unmute", "解除禁言", EntryScope::Group, CommandKind::Utility, true, 24, action("group.moderation.unmute")),
        ep("ban", "封禁成员", EntryScope::Group, CommandKind::Utility, true, 25, action("group.moderation.ban")),
        ep("unban", "解封成员", EntryScope::Group, CommandKind::Utility, true, 26, action("group.moderation.unban")),
        ep("kick", "踢出成员", EntryScope::Group, CommandKind::Utility, true, 27, action("group.moderation.kick")),
        ep("del", "删除回复消息", EntryScope::Group, CommandKind::Utility, true, 28, action("group.moderation.delete")),
        ep("cancel", "取消当前输入", EntryScope::Group, CommandKind::Utility, false, 29, action("system.cancel_input")),
        ep("verify", "群内验证", EntryScope::Group, CommandKind::Utility, false, 30, action("group.member.verify")),
        ep("mygroup", "本群资料", EntryScope::Group, CommandKind::Utility, false, 31, action("group.member.mygroup")),
        ep_aliases(ep("search", "群内搜索", EntryScope::Group, CommandKind::Utility, false, 32, action("search.query")), &["s", "so"]),
        ep("config", "频道设置", EntryScope::Channel, CommandKind::Menu, false, 10, page("cmd:channel:config")),
    ]
}
fn scope_of(entry: &EntrypointSpec) -> CommandScope {
    match entry.scope {
        EntryScope::Bot => CommandScope::Private,
        EntryScope::Group if entry.admin_only => CommandScope::GroupAdmin,
        EntryScope::Group => CommandScope::GroupMember,
        EntryScope::Channel => CommandScope::Channel,
    }
}
fn scope_rank(scope: CommandScope) -> u8 {
    match scope { CommandScope::Private => 0, CommandScope::GroupMember => 1, CommandScope::GroupAdmin => 2, CommandScope::Channel => 3 }
}
pub fn all() -> &'static [CommandSpec] {
    static COMMANDS: OnceLock<Vec<CommandSpec>> = OnceLock::new();
    COMMANDS.get_or_init(|| {
        let mut out: Vec<(u8, u32, usize, CommandSpec)> = entrypoints().into_iter().enumerate()
            .map(|(seq, spec)| { let scope = scope_of(&spec); (scope_rank(scope), spec.order, seq, CommandSpec { spec, scope }) })
            .collect();
        out.sort_by_key(|(rank, order, seq, _)| (*rank, *order, *seq));
        out.into_iter().map(|(_, _, _, spec)| spec).collect()
    })
}
pub fn published_for(scope: CommandScope, brand_name: &str) -> Vec<BotCommand> {
    all().iter().filter(|c| c.spec.published && c.scope == scope).map(|c| BotCommand {
        command: c.spec.command.clone(),
        description: c.spec.title.replace("{brand}", brand_name),
    }).collect()
}
/// 群内搜索命令（含 `/s`、`/so` 别名）统一由命令注册表解析，不再硬编码前缀。
pub(crate) fn is_group_search_command(text: &str) -> bool {
    let trimmed = text.trim_start();
    if !trimmed.starts_with('/') {
        return false;
    }
    let head = trimmed.split_whitespace().next().unwrap_or("");
    let name = head.split('@').next().unwrap_or("").trim_start_matches('/').to_ascii_lowercase();
    if name.is_empty() {
        return false;
    }
    let spec = find_for_scope(&name, CommandScope::GroupAdmin)
        .or_else(|| find_for_scope(&name, CommandScope::GroupMember));
    matches!(spec.map(|s| s.target()), Some(EntryTarget::Action { action_id }) if action_id.as_str() == "search.query")
}

pub fn find_for_scope(name: &str, scope: CommandScope) -> Option<&'static CommandSpec> {
    let name = name.trim_start_matches('/').to_ascii_lowercase();
    all().iter().find(|c| {
        c.scope == scope
            && (c.spec.command == name || c.spec.aliases.iter().any(|alias| alias == &name))
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn command_names_and_uniqueness_follow_contract() {
        for c in all() { assert!(c.spec.validate().is_empty(), "{:?}", c.spec.validate()); }
        let mut keys = HashSet::new();
        for c in all() { assert!(keys.insert(format!("{:?}:{}", c.spec.scope, c.spec.command))); }
        assert_eq!(entrypoints().len(), 26);
    }
    #[test]
    fn command_lookup_never_crosses_scope() {
        assert!(find_for_scope("rank", CommandScope::GroupAdmin).is_none());
        assert!(find_for_scope("rank", CommandScope::GroupMember).is_none());
        assert!(find_for_scope("rank", CommandScope::Channel).is_none());
        assert_eq!(find_for_scope("rank", CommandScope::Private).map(|c| c.name()), Some("rank"));
        assert_eq!(find_for_scope("config", CommandScope::GroupAdmin).map(|c| c.name()), Some("config"));
        assert_eq!(find_for_scope("config", CommandScope::Channel).map(|c| c.name()), Some("config"));
        assert!(find_for_scope("config", CommandScope::Private).is_none());
        assert_eq!(find_for_scope("s", CommandScope::GroupMember).map(|c| c.name()), Some("search"));
        assert_eq!(find_for_scope("so", CommandScope::GroupMember).map(|c| c.name()), Some("search"));
        assert!(find_for_scope("s", CommandScope::Private).is_none());
        assert!(find_for_scope("warn", CommandScope::GroupAdmin).is_some());
        assert!(find_for_scope("warn", CommandScope::GroupMember).is_none());
        assert!(find_for_scope("warns", CommandScope::GroupMember).is_some());
        assert_eq!(find_for_scope("cancel", CommandScope::GroupMember).map(|c| c.name()), Some("cancel"));
        assert!(is_group_search_command("/s 高清"));
        assert!(is_group_search_command("/so@test_bot 高清"));
        assert!(!is_group_search_command("/start"));
        assert!(!is_group_search_command("普通消息"));
    }

    #[test]
    fn menu_commands_cover_all_three_channels() {
        let menu: Vec<_> = entrypoints().into_iter().filter(|e| e.kind == CommandKind::Menu).collect();
        assert!(menu.iter().any(|e| e.scope == EntryScope::Bot && e.command == "start"));
        assert!(menu.iter().any(|e| e.scope == EntryScope::Group && e.command == "config"));
        assert!(menu.iter().any(|e| e.scope == EntryScope::Channel && e.command == "config"));
    }
}
