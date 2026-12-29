//! 原「菜单页」型的 8 条命令（`hotkeys` / `rank` / `key` / `invite` / `recharge` /
//! `privacy` / 群 `config` / 频道 `config`）—— §11 步骤 7，按 §9 迁移表定形。
//!
//! 旧模型里它们 `EntryTarget::Page` 指向 MenuDoc 页面，页面里挂着变量与按钮；
//! 新模型里**流程骨架来自代码**（§9）：
//!
//! | 命令 | 流程 | 旧页面的那块去了哪 |
//! |---|---|---|
//! | `/hotkeys` | `Choose(时间窗)` → `Call(hot.keywords.query)` → Done | 旧页 6 个按钮 = 5 个时间窗 + 返回；返回按钮不要（主页是面） |
//! | `/rank` | `Choose(榜单)` → `Call(ranking.entries.query)` → Done | 旧页 5 个按钮 = 4 个榜 + 返回 |
//! | `/key` | `Choose(热门/到期)` → `Call(ads.keyword.*.query)` → Done | 旧页 4 个按钮 = 2 个入口 + 返回×2 |
//! | `/recharge` | `Choose(USDT)` → `Call(wallet.recharge.options)` → Done | 旧页 3 个按钮 |
//! | `/invite` | `Call(earn.share_links.query)` → Done | 旧页 2 个按钮（分享链接由端口给数据） |
//! | `/privacy` | 单步 `Show`（静态长文） | 旧页 2 个按钮（返回） |
//! | 群 `/config` | `Show` → `Call(group.settings.open)` → Done | 旧页 1 个「打开群设置」按钮 = 动作 |
//! | 频道 `/config` | 同上 | 同上 |
//!
//! **「返回首页 / 返回菜单」按钮不迁**：主页是「面」（`chat_menu_button` / `/start`），
//! 不是流程里的一个目标（§1：`/start` 不是命令，按钮也不能指向它）——§9 把这类
//! 样板按钮记成 33% 噪声，新模型不再需要。
//!
//! `config` 群/频道同名不同 scope —— 新引擎按 `(scope, name)` 查，两条都保留。

use std::collections::BTreeMap;

use sousou_core::flow::{
    AskStep, CallStep, ChooseStep, CommandCopy, CommandSpec, DoneStep, EntryScope, FlowDef,
    FlowOption, FlowStep, ShowStep, StepCopy,
};

// ---------------------------------------------------------------------------
// 命令声明（§7 第 1 步）—— 8 条
// ---------------------------------------------------------------------------

pub fn hotkeys_command() -> CommandSpec {
    CommandSpec {
        name: "hotkeys".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "热搜榜".into(),
        flow: "bot.hotkeys.choose".into(),
    }
}

pub fn rank_command() -> CommandSpec {
    CommandSpec {
        name: "rank".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "榜单总览".into(),
        flow: "bot.rank.choose".into(),
    }
}

pub fn key_command() -> CommandSpec {
    CommandSpec {
        name: "key".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "关键词广告".into(),
        flow: "bot.key.choose".into(),
    }
}

pub fn invite_command() -> CommandSpec {
    CommandSpec {
        name: "invite".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "邀请好友".into(),
        flow: "bot.invite.query".into(),
    }
}

pub fn recharge_command() -> CommandSpec {
    CommandSpec {
        name: "recharge".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "充值".into(),
        flow: "bot.recharge.choose".into(),
    }
}

pub fn privacy_command() -> CommandSpec {
    CommandSpec {
        name: "privacy".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "隐私政策".into(),
        flow: "bot.privacy.show".into(),
    }
}

pub fn group_config_command() -> CommandSpec {
    CommandSpec {
        name: "config".into(),
        aliases: vec![],
        scope: EntryScope::Group,
        admin_only: true,
        description: "群设置".into(),
        flow: "group.config.open".into(),
    }
}

pub fn channel_config_command() -> CommandSpec {
    CommandSpec {
        name: "config".into(),
        aliases: vec![],
        scope: EntryScope::Channel,
        admin_only: false,
        description: "频道设置".into(),
        flow: "channel.config.open".into(),
    }
}

// ---------------------------------------------------------------------------
// 流程骨架（§7 第 2 步）
// ---------------------------------------------------------------------------

fn option(id: &str, label: &str, next: &str) -> FlowOption {
    FlowOption { id: id.into(), label: label.into(), next: Some(next.into()) }
}

fn choose(id: &str, options: Vec<FlowOption>, next: &str) -> FlowStep {
    FlowStep::Choose(ChooseStep { id: id.into(), options, next: Some(next.into()) })
}

fn call(id: &str, action: &str, next: &str) -> FlowStep {
    FlowStep::Call(CallStep { id: id.into(), action: action.into(), next: Some(next.into()) })
}

fn done() -> FlowStep {
    FlowStep::Done(DoneStep { id: "done".into() })
}

/// `/hotkeys`：5 个时间窗 → 查热搜词。
pub fn hotkeys_flow() -> FlowDef {
    FlowDef {
        id: "bot.hotkeys.choose".into(),
        steps: vec![
            choose(
                "window",
                vec![
                    option("today", "今天", "query"),
                    option("3d", "近三天", "query"),
                    option("7d", "近七天", "query"),
                    option("30d", "近一月", "query"),
                    option("90d", "近三月", "query"),
                ],
                "query",
            ),
            call("query", "hot.keywords.query", "done"),
            done(),
        ],
    }
}

/// `/rank`：4 个榜 → 查榜单条目。
pub fn rank_flow() -> FlowDef {
    FlowDef {
        id: "bot.rank.choose".into(),
        steps: vec![
            choose(
                "board",
                vec![
                    option("newcomer", "新秀榜", "query"),
                    option("channel", "频道榜", "query"),
                    option("group", "群组榜", "query"),
                    option("video", "内容榜", "query"),
                ],
                "query",
            ),
            call("query", "ranking.entries.query", "done"),
            done(),
        ],
    }
}

/// `/key`：热门 / 7 天内到期 → 两条分支各查各的。
pub fn key_flow() -> FlowDef {
    FlowDef {
        id: "bot.key.choose".into(),
        steps: vec![
            choose(
                "tab",
                vec![
                    option("hot", "热门关键词", "hot"),
                    option("expiring", "7 天内到期", "expiring"),
                ],
                "hot",
            ),
            call("hot", "ads.keyword.hot.query", "done"),
            call("expiring", "ads.keyword.expiring.query", "done"),
            done(),
        ],
    }
}

/// `/recharge`：充值方式 → 充值选项 → 输入金额 → 下单。
///
/// 输入步（`amount`）在 flow 里（§13：会话只走 Session，不许动作自存）：
/// 旧模型里 `wallet.recharge.create_order` 用 `ActionPrompt` 自己收金额。
pub fn recharge_flow() -> FlowDef {
    FlowDef {
        id: "bot.recharge.choose".into(),
        steps: vec![
            choose("method", vec![option("usdt_trc20", "USDT (TRC20)", "options")], "options"),
            call("options", "wallet.recharge.options", "amount"),
            FlowStep::Ask(AskStep { id: "amount".into(), next: Some("create".into()) }),
            call("create", "wallet.recharge.create_order", "done"),
            done(),
        ],
    }
}

/// `/invite`：直接查分享链接（旧页面的「分享好友」按钮 = 端口给的数据）。
pub fn invite_flow() -> FlowDef {
    FlowDef {
        id: "bot.invite.query".into(),
        steps: vec![
            call("query", "earn.share_links.query", "done"),
            done(),
        ],
    }
}

/// `/privacy`：静态长文一屏。
pub fn privacy_flow() -> FlowDef {
    FlowDef {
        id: "bot.privacy.show".into(),
        steps: vec![
            FlowStep::Show(ShowStep {
                id: "show".into(),
                next: Some("done".into()),
                buttons: vec![],
            }),
            done(),
        ],
    }
}

/// 群 `/config`：一屏 → 打开当前群设置（旧页面的按钮 = 这个动作）。
pub fn group_config_flow() -> FlowDef {
    FlowDef {
        id: "group.config.open".into(),
        steps: vec![
            FlowStep::Show(ShowStep {
                id: "show".into(),
                next: Some("open".into()),
                buttons: vec![],
            }),
            call("open", "group.settings.open", "done"),
            done(),
        ],
    }
}

/// 频道 `/config`：同群 config。
pub fn channel_config_flow() -> FlowDef {
    FlowDef {
        id: "channel.config.open".into(),
        steps: vec![
            FlowStep::Show(ShowStep {
                id: "show".into(),
                next: Some("open".into()),
                buttons: vec![],
            }),
            call("open", "group.settings.open", "done"),
            done(),
        ],
    }
}

// ---------------------------------------------------------------------------
// 默认文案（§7 第 2 步顺带写）
// ---------------------------------------------------------------------------

fn step(title: &str, prompt: &str) -> StepCopy {
    StepCopy {
        title: title.into(),
        prompt: prompt.into(),
        placeholder: String::new(),
        hint: String::new(),
    }
}

fn copy_of(
    description: &str,
    entry_hint: &str,
    steps: &[(&str, &str, &str)],
) -> CommandCopy {
    let mut map = BTreeMap::new();
    for (id, title, prompt) in steps {
        map.insert((*id).to_string(), step(title, prompt));
    }
    CommandCopy {
        description: description.into(),
        entry_hint: entry_hint.into(),
        steps: map,
        buttons: BTreeMap::new(),
    }
}

pub fn hotkeys_copy() -> CommandCopy {
    copy_of("热搜榜", "查看当前热搜词", &[
        ("window", "热搜榜 · 时间窗", "🔥 热搜榜 · 时间窗\n\n请选择时间窗"),
        ("query", "查询热搜词", "正在查询热搜词…"),
        ("done", "完成", ""),
    ])
}

pub fn rank_copy() -> CommandCopy {
    copy_of("榜单总览", "查看各类榜单", &[
        ("board", "榜单总览", "🏆 榜单总览\n\n请选择榜单"),
        ("query", "查询榜单条目", "正在查询榜单…"),
        ("done", "完成", ""),
    ])
}

pub fn key_copy() -> CommandCopy {
    copy_of("关键词广告", "查看关键词广告", &[
        ("tab", "关键词广告", "📈 关键词广告\n\n请选择查看哪类关键词"),
        ("hot", "热门关键词", "正在查询热门关键词…"),
        ("expiring", "7 天内到期", "正在查询即将到期的关键词…"),
        ("done", "完成", ""),
    ])
}

pub fn recharge_copy() -> CommandCopy {
    copy_of("充值", "选择充值方式", &[
        ("method", "充值方式", "👇 请选择存款方式"),
        ("options", "充值选项", "正在获取充值选项…"),
        ("amount", "充值金额", "💳 请输入充值金额（例如 <code>12.5</code>）；发送 /cancel 取消。"),
        ("create", "创建充值订单", "正在创建充值订单…"),
        ("done", "完成", ""),
    ])
}

pub fn invite_copy() -> CommandCopy {
    copy_of("邀请好友", "查看邀请链接与奖励", &[
        ("query", "邀请好友", "💌 正在获取邀请链接…"),
        ("done", "完成", ""),
    ])
}

pub fn privacy_copy() -> CommandCopy {
    copy_of(
        "隐私政策",
        "查看隐私与数据说明",
        &[(
            "show",
            "隐私政策",
            "🔒 <b>{品牌} 隐私与数据说明</b>\n\n本机器人仅处理提供服务所必需的账号标识、搜索关键词与公开群频道资料。\n搜索日志用于结果排序、反滥用与收益结算；不向无关第三方出售个人信息。\n需要查询、更正或删除个人数据，请在 Bot 内发送 /report 留言。\n详细政策以运营主体公示版本为准。",
        ), ("done", "完成", "")],
    )
}

pub fn group_config_copy() -> CommandCopy {
    copy_of("群设置", "查看并修改本群设置", &[
        ("show", "群组设置", "🛡 群组设置\n\n点击下方按钮打开当前群设置。"),
        ("open", "打开群设置", "正在打开群设置…"),
        ("done", "完成", ""),
    ])
}

pub fn channel_config_copy() -> CommandCopy {
    copy_of("频道设置", "查看并修改本频道设置", &[
        ("show", "频道设置", "📣 频道设置\n\n点击下方按钮打开当前频道设置。"),
        ("open", "打开频道设置", "正在打开频道设置…"),
        ("done", "完成", ""),
    ])
}

// ---------------------------------------------------------------------------
// 汇总（注册表用）
// ---------------------------------------------------------------------------

pub fn commands() -> Vec<CommandSpec> {
    vec![
        hotkeys_command(),
        rank_command(),
        key_command(),
        invite_command(),
        recharge_command(),
        privacy_command(),
        group_config_command(),
        channel_config_command(),
    ]
}

pub fn flows() -> Vec<FlowDef> {
    vec![
        hotkeys_flow(),
        rank_flow(),
        key_flow(),
        invite_flow(),
        recharge_flow(),
        privacy_flow(),
        group_config_flow(),
        channel_config_flow(),
    ]
}

pub fn copies() -> BTreeMap<String, CommandCopy> {
    let mut out = BTreeMap::new();
    out.insert("bot:hotkeys".into(), hotkeys_copy());
    out.insert("bot:rank".into(), rank_copy());
    out.insert("bot:key".into(), key_copy());
    out.insert("bot:invite".into(), invite_copy());
    out.insert("bot:recharge".into(), recharge_copy());
    out.insert("bot:privacy".into(), privacy_copy());
    out.insert("group:config".into(), group_config_copy());
    out.insert("channel:config".into(), channel_config_copy());
    out
}
