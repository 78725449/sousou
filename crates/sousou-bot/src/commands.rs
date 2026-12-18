//! 命令注册表：命令、作用域、能力 id 的唯一来源。
//!
//! 与 `menu_items` 的分工：
//! - 斜杠命令是**快捷入口**，只指向能力；
//! - 多级按钮导航由菜单树负责。
//! 两者都不承载业务实现，业务只在能力层。
//!
//! 旧 maotan 命令（/wallet /withdraw /newad /group_settings）已从注册表和 handler 中彻底移除。
//! Planned 能力对应的命令由统一 planned_page 响应（筹备中），不再各自拼临时提示。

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

/// SOSO 命令全集（2026-12-18 采集版）：Ready 能力直接生效，Planned 能力由统一 planned_page 渲染。
/// 顺序即 Telegram 命令菜单顺序；旧 maotan 命令（/wallet /withdraw /newad /group_settings）已移除。
pub const COMMANDS: &[CommandSpec] = &[
    // 私聊
    cmd("start", "打开{brand}导航", CommandScope::Private, "nav.start", true),
    cmd("help", "❓ 使用帮助", CommandScope::Private, "help.home", true),
    cmd("hotkeys", "🔥 热搜", CommandScope::Private, "hot.window", true),
    cmd("rank", "🏆 群频道榜", CommandScope::Private, "ranking.overview", true),
    cmd("key", "🔑 关键词广告查价", CommandScope::Private, "ads.keyword_price", true),
    cmd("stickers", "😀 贴纸库", CommandScope::Private, "nav.stickers", true),
    cmd("invite", "📨 邀请好友", CommandScope::Private, "me.invite", true),
    cmd("submit", "📥 提交收录", CommandScope::Private, "submit.index", true),
    cmd("recharge", "💳 充值", CommandScope::Private, "me.recharge", true),
    cmd("report", "🚨 举报", CommandScope::Private, "report.private", true),
    cmd("privacy", "🔒 隐私政策", CommandScope::Private, "help.privacy", true),
    cmd("cancel", "取消当前输入", CommandScope::Private, "nav.start", true),
    // 群成员
    cmd("s", "🔍 群内搜索", CommandScope::GroupMember, "group.search", true),
    cmd("so", "🔍 群内搜索", CommandScope::GroupMember, "group.search", true),
    cmd("msgrank", "📊 今日发言榜", CommandScope::GroupMember, "group.msgrank", true),
    cmd("mygroup", "👥 我的群资料", CommandScope::GroupMember, "group.settings", true),
    cmd("verify", "✅ 继续入群验证", CommandScope::GroupMember, "group.captcha", true),
    cmd("report", "🚨 举报", CommandScope::GroupMember, "report.private", true),
    // 群管理
    cmd("config", "⚙️ 群设置", CommandScope::GroupAdmin, "group.settings", true),
    cmd("reload", "🔄 刷新群权限", CommandScope::GroupAdmin, "group.reload", true),
    cmd("stats", "📈 群统计", CommandScope::GroupAdmin, "group.stats", true),
    cmd("warn", "⚠️ 警告成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("warns", "📋 查看警告", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("unwarn", "✅ 清除警告", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("tag", "🏷 设置答疑志愿者标签", CommandScope::GroupAdmin, "group.tags", true),
    cmd("untag", "🏷 清除答疑志愿者标签", CommandScope::GroupAdmin, "group.tags", true),
    cmd("grouptools", "🧰 发布群工具卡", CommandScope::GroupAdmin, "group.tools", true),
    cmd("poll", "📊 发起投票", CommandScope::GroupAdmin, "group.tools", true),
    cmd("quiz", "❓ 发起答题", CommandScope::GroupAdmin, "group.tools", true),
    cmd("save", "⭐ 加入群精华", CommandScope::GroupAdmin, "group.tools", true),
    cmd("guide", "📖 查看群指南", CommandScope::GroupAdmin, "group.tools", true),
    cmd("guard", "🛡 加强守群 30 分钟", CommandScope::GroupAdmin, "group.tools", true),
    cmd("mute", "🔇 禁言成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("unmute", "🔊 解除禁言", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("kick", "👢 踢出成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("ban", "🚫 封禁成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("unban", "✅ 解封成员", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("del", "🗑 删除回复消息", CommandScope::GroupAdmin, "group.moderation", true),
    cmd("report", "🚨 举报", CommandScope::GroupAdmin, "report.private", true),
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
    fn soso_commands_are_registered_and_legacy_ones_removed() {
        let private: Vec<String> = published_for(CommandScope::Private, "搜搜")
            .into_iter()
            .map(|c| c.command)
            .collect();
        for expected in [
            "start", "help", "hotkeys", "rank", "key", "stickers", "invite", "submit", "recharge",
            "report", "privacy", "cancel",
        ] {
            assert!(private.contains(&expected.to_string()), "missing /{expected}: {private:?}");
        }
        let member: Vec<String> = published_for(CommandScope::GroupMember, "搜搜")
            .into_iter()
            .map(|c| c.command)
            .collect();
        for expected in ["s", "so", "msgrank", "mygroup", "verify", "report"] {
            assert!(member.contains(&expected.to_string()), "missing /{expected}: {member:?}");
        }
        let admin: Vec<String> = published_for(CommandScope::GroupAdmin, "搜搜")
            .into_iter()
            .map(|c| c.command)
            .collect();
        for expected in [
            "config", "reload", "stats", "warn", "warns", "unwarn", "tag", "untag", "grouptools",
            "poll", "quiz", "save", "guide", "guard", "mute", "unmute", "ban", "unban", "kick",
            "del", "report",
        ] {
            assert!(admin.contains(&expected.to_string()), "missing /{expected}: {admin:?}");
        }
        for legacy in ["wallet", "withdraw", "newad", "group_settings"] {
            assert!(find(legacy).is_none(), "/{legacy} should be removed from the command registry");
        }
    }
}
