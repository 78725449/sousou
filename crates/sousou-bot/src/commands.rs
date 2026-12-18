//! 命令注册表：命令、作用域、能力 id 的唯一来源。
//!
//! 与 `menu_items` 的分工：
//! - 斜杠命令是**快捷入口**，只指向能力；
//! - 多级按钮导航由菜单树负责。
//! 两者都不承载业务实现，业务只在能力层。
//!
//! `published=false` 的是旧 maotan 入口，仍保留解析以避免旧消息失效，
//! 但不再出现在 Telegram 命令菜单中；迁移完成后直接删除。

use teloxide::types::BotCommand;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandScope {
    Private,
    GroupMember,
    GroupAdmin,
}

#[derive(Debug, Clone, Copy)]
pub struct CommandSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub scope: CommandScope,
    pub capability: &'static str,
    pub published: bool,
}

const fn cmd(
    name: &'static str,
    description: &'static str,
    scope: CommandScope,
    capability: &'static str,
    published: bool,
) -> CommandSpec {
    CommandSpec { name, description, scope, capability, published }
}

/// SOSO 命令基线 + 迁移期保留项。顺序即命令菜单顺序。
pub const COMMANDS: &[CommandSpec] = &[
    // 私聊
    cmd("start", "打开{brand}导航", CommandScope::Private, "nav.start", true),
    cmd("hotkeys", "🔥 热搜", CommandScope::Private, "hot.window", true),
    cmd("rank", "🏆 群频道榜", CommandScope::Private, "ranking.overview", true),
    cmd("invite", "📨 邀请好友", CommandScope::Private, "me.invite", true),
    cmd("submit", "📥 提交收录", CommandScope::Private, "submit.index", true),
    cmd("recharge", "💳 充值", CommandScope::Private, "me.recharge", true),
    cmd("report", "🚨 举报", CommandScope::Private, "report.private", true),
    cmd("cancel", "取消当前输入", CommandScope::Private, "nav.start", true),
    // 迁移期保留解析、但不再展示
    cmd("wallet", "旧版钱包入口", CommandScope::Private, "me.billing", false),
    cmd("withdraw", "旧版提现入口", CommandScope::Private, "wallet.withdraw", false),
    cmd("newad", "旧版广告入口", CommandScope::Private, "ads.center", false),
    // 群成员
    cmd("s", "🔍 群内搜索", CommandScope::GroupMember, "group.search", true),
    cmd("so", "🔍 群内搜索", CommandScope::GroupMember, "group.search", true),
    cmd("mygroup", "👥 我的群资料", CommandScope::GroupMember, "group.settings", true),
    cmd("verify", "✅ 继续入群验证", CommandScope::GroupMember, "group.captcha", true),
    cmd("report", "🚨 举报", CommandScope::GroupMember, "report.private", true),
    // 群管理
    cmd("config", "⚙️ 群设置", CommandScope::GroupAdmin, "group.settings", true),
    cmd("warn", "⚠️ 警告成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("unwarn", "✅ 清除警告", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("warns", "📋 查看警告", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("mute", "🔇 禁言成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("unmute", "🔊 解除禁言", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("kick", "👢 踢出成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("ban", "🚫 封禁成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("unban", "✅ 解封成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("del", "🗑 删除回复消息", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("report", "🚨 举报", CommandScope::GroupAdmin, "report.private", true),
    cmd("group_settings", "旧版群设置入口", CommandScope::GroupAdmin, "group.settings", false),
];

pub fn published_for(scope: CommandScope, brand_name: &str) -> Vec<BotCommand> {
    COMMANDS
        .iter()
        .filter(|c| c.published && c.scope == scope)
        .map(|c| BotCommand {
            command: c.name.to_string(),
            description: c.description.replace("{brand}", brand_name),
        })
        .collect()
}

pub fn find(name: &str) -> Option<&'static CommandSpec> {
    let name = name.trim_start_matches('/').to_ascii_lowercase();
    COMMANDS.iter().find(|c| c.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn command_names_follow_telegram_rules() {
        for c in COMMANDS {
            assert!(!c.name.is_empty() && c.name.len() <= 32);
            assert!(c.name.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_'));
        }
    }

    #[test]
    fn same_scope_has_no_duplicate_names() {
        for scope in [CommandScope::Private, CommandScope::GroupMember, CommandScope::GroupAdmin] {
            let mut seen = HashSet::new();
            for c in COMMANDS.iter().filter(|c| c.scope == scope && c.published) {
                assert!(seen.insert(c.name), "duplicate /{} in {:?}", c.name, scope);
            }
        }
    }

    #[test]
    fn soso_entries_are_published_but_legacy_ones_are_hidden() {
        let names: Vec<_> = published_for(CommandScope::Private, "搜搜").into_iter().map(|c| c.command).collect();
        assert!(names.contains(&"hotkeys".to_string()));
        assert!(names.contains(&"rank".to_string()));
        assert!(!names.contains(&"wallet".to_string()));
        assert!(!names.contains(&"newad".to_string()));
        assert!(published_for(CommandScope::GroupAdmin, "搜搜").iter().any(|c| c.command == "config"));
        assert!(!published_for(CommandScope::GroupAdmin, "搜搜").iter().any(|c| c.command == "group_settings"));
    }
}


