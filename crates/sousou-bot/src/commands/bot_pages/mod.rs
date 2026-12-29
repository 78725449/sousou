//! 原「菜单页」型的 8 条命令（`hotkeys` / `rank` / `key` / `invite` / `recharge` /
//! `privacy` / 群 `config` / 频道 `config`）—— §11 步骤 7。
//!
//! 旧模型里它们 `EntryTarget::Page` 指向 MenuDoc 页面；新模型改成 **`Show` 一屏**
//! （流程骨架 = 单步 Show；文案取旧页面的 title/body，保留 `{品牌}` 占位符）。
//!
//! `config` 群/频道同名不同 scope —— 新引擎按 `(scope, name)` 查，两条都保留。

use std::collections::BTreeMap;

use sousou_core::flow::{
    CommandCopy, CommandSpec, DoneStep, EntryScope, FlowDef, FlowStep, ShowStep, StepCopy,
};

pub struct BotPage {
    pub name: &'static str,
    pub scope: EntryScope,
    pub admin_only: bool,
    pub description: &'static str,
    pub title: &'static str,
    pub body: &'static str,
    /// flow id（字面量；守卫 5/6 扫它）。
    pub flow: &'static str,
}

pub const BOT_PAGES: &[BotPage] = &[
    BotPage {
        name: "hotkeys",
        scope: EntryScope::Bot,
        admin_only: false,
        description: "hotkeys",
        title: "热搜榜",
        flow: "bot.hotkeys.show",
        body: "🔥 热搜榜 · 时间窗\n\n请选择时间窗",
    },
    BotPage {
        name: "rank",
        scope: EntryScope::Bot,
        admin_only: false,
        description: "rank",
        title: "榜单总览",
        flow: "bot.rank.show",
        body: "🏆 榜单总览\n\n请选择榜单",
    },
    BotPage {
        name: "key",
        scope: EntryScope::Bot,
        admin_only: false,
        description: "key",
        title: "关键词广告首页",
        flow: "bot.key.show",
        body: "广告页正文",
    },
    BotPage {
        name: "invite",
        scope: EntryScope::Bot,
        admin_only: false,
        description: "invite",
        title: "邀请好友",
        flow: "bot.invite.show",
        body: "💌 <b>邀请好友</b>\n\n分享邀请链接，好友加入即得奖励。",
    },
    BotPage {
        name: "recharge",
        scope: EntryScope::Bot,
        admin_only: false,
        description: "recharge",
        title: "充值方式",
        flow: "bot.recharge.show",
        body: "👇 请选择存款方式",
    },
    BotPage {
        name: "privacy",
        scope: EntryScope::Bot,
        admin_only: false,
        description: "privacy",
        title: "隐私政策",
        flow: "bot.privacy.show",
        body: "🔒 <b>{品牌} 隐私与数据说明</b>\n\n本机器人仅处理提供服务所必需的账号标识、搜索关键词与公开群频道资料。\n搜索日志用于结果排序、反滥用与收益结算；不向无关第三方出售个人信息。\n需要查询、更正或删除个人数据，请在 Bot 内发送 /report 留言。\n详细政策以运营主体公示版本为准。",
    },
    BotPage {
        name: "config",
        scope: EntryScope::Group,
        admin_only: true,
        description: "群设置",
        title: "群组设置",
        flow: "group.config.show",
        body: "🛡 群组设置\n\n点击下方按钮打开当前群设置。",
    },
    BotPage {
        name: "config",
        scope: EntryScope::Channel,
        admin_only: false,
        description: "频道设置",
        title: "频道设置",
        flow: "channel.config.show",
        body: "📣 频道设置\n\n点击下方按钮打开当前频道设置。",
    },
];

fn scope_text(scope: EntryScope) -> &'static str {
    match scope {
        EntryScope::Bot => "bot",
        EntryScope::Group => "group",
        EntryScope::Channel => "channel",
    }
}

pub fn command_of(m: &BotPage) -> CommandSpec {
    CommandSpec {
        name: m.name.into(),
        aliases: vec![],
        scope: m.scope,
        admin_only: m.admin_only,
        description: m.description.into(),
        flow: m.flow.into(),
    }
}

/// 单步 `Show` + `Done`：一屏静态内容（原页面形状）。
pub fn flow_of(m: &BotPage) -> FlowDef {
    FlowDef {
        id: m.flow.into(),
        steps: vec![
            FlowStep::Show(ShowStep { id: "show".into(), next: Some("done".into()), buttons: vec![] }),
            FlowStep::Done(DoneStep { id: "done".into() }),
        ],
    }
}

pub fn copy_of(m: &BotPage) -> CommandCopy {
    let mut steps = BTreeMap::new();
    steps.insert(
        "show".to_string(),
        StepCopy {
            title: m.title.into(),
            prompt: m.body.into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    steps.insert(
        "done".to_string(),
        StepCopy {
            title: "完成".into(),
            prompt: String::new(),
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

pub fn copy_key(m: &BotPage) -> String {
    format!("{}:{}", scope_text(m.scope), m.name)
}

pub fn commands() -> Vec<CommandSpec> {
    BOT_PAGES.iter().map(command_of).collect()
}

pub fn flows() -> Vec<FlowDef> {
    BOT_PAGES.iter().map(flow_of).collect()
}

pub fn copies() -> BTreeMap<String, CommandCopy> {
    BOT_PAGES.iter().map(|m| (copy_key(m), copy_of(m))).collect()
}
