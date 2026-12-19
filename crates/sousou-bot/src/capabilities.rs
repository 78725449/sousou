//! 能力注册表：三个前端共享的**唯一能力目录**。
//!
//! 关键契约：能力与渲染面解耦。“MiniApp 搜索页热榜 / 发现页 UI 不动”只是
//! `MiniappPolicy::Frozen` 这一渲染策略，不代表能力被冻结；底层仍由同一份
//! 能力、同一份数据源驱动。Bot、MiniApp、后台编排只是三个平级适配器。

use crate::page_view::{ButtonSpec, PageView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Telegram,
    MiniApp,
    Orchestrator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityStatus {
    /// 当前已经可用（Bot 端可触达）。
    Ready,
    /// 已登记、尚未实现；由框架统一渲染“筹备中”，不得挂空壳入口。
    Planned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiniappPolicy {
    /// 现有 MiniApp 组件与布局保持不动，只共享底层能力与数据。
    Frozen,
    /// 允许按新版设计重做渲染。
    Rebuilt,
    /// MiniApp 不暴露该能力。
    Absent,
}

#[derive(Debug, Clone, Copy)]
pub struct Capability {
    pub id: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub status: CapabilityStatus,
    pub surfaces: &'static [Surface],
    pub miniapp: MiniappPolicy,
}

const TG: &[Surface] = &[Surface::Telegram];
const TG_MINI: &[Surface] = &[Surface::Telegram, Surface::MiniApp];
const TG_MINI_ORCH: &[Surface] = &[Surface::Telegram, Surface::MiniApp, Surface::Orchestrator];
const TG_ORCH: &[Surface] = &[Surface::Telegram, Surface::Orchestrator];

const fn cap(
    id: &'static str,
    title: &'static str,
    group: &'static str,
    status: CapabilityStatus,
    surfaces: &'static [Surface],
    miniapp: MiniappPolicy,
) -> Capability {
    Capability { id, title, group, status, surfaces, miniapp }
}

/// 目录顺序即导航/文档顺序。新增能力必须先在这里登记，再写实现。
pub const CAPABILITIES: &[Capability] = &[
    // ── 导航与搜索 ─────────────────────────────────────────────
    cap("nav.start", "起始菜单", "导航", CapabilityStatus::Ready, TG_MINI_ORCH, MiniappPolicy::Rebuilt),
    cap("hot.window", "热搜时间窗", "搜索", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Frozen),
    cap("discover.categories", "发现分类", "搜索", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Frozen),
    cap("ranking.overview", "榜单总览", "搜索", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Frozen),
    cap("ranking.board", "四榜明细", "搜索", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Frozen),
    cap("search.keyword", "关键词搜索", "搜索", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Frozen),
    cap("search.peer", "频道/群组详情卡", "搜索", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("search.aggregate", "聚合搜索（自有+第三方）", "搜索", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Frozen),
    cap("nav.stickers", "贴纸库", "搜索", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    // ── 我的 / 增长 ────────────────────────────────────────────
    cap("me.overview", "我的总览", "我的", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("me.marketing", "营销中心", "我的", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("me.billing", "历史账单", "我的", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("me.recharge", "充值", "我的", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("me.recharge.okpay", "Okpay 充值", "我的", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("me.invite", "邀请好友", "我的", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("me.growth", "增长台", "增长", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("me.report", "增长报表", "增长", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("me.recall", "召回提醒", "增长", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("me.assets", "群组/频道资产", "增长", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("bot.clone", "克隆机器人", "首页", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("growth.auto_self", "自动自荐", "增长", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("growth.mutual_push", "互推", "增长", CapabilityStatus::Planned, TG_MINI, MiniappPolicy::Rebuilt),
    cap("growth.assist", "助力", "增长", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("growth.boost", "付费放大", "增长", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("growth.botgram", "Botgram 变现", "增长", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("invite.tiers", "多级邀请与佣金", "增长", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("invite.leaderboard", "今日邀请排行榜", "增长", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("invite.bonus", "红利计划", "增长", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    // ── 帮助 / 赚钱 ────────────────────────────────────────────
    cap("help.home", "帮助首页", "帮助", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("help.search", "搜索帮助", "帮助", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("help.index", "收录帮助", "帮助", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("help.admin", "群管帮助", "帮助", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("help.growth", "增长帮助", "帮助", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("help.earn", "赚钱帮助", "帮助", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("help.commands", "命令说明", "帮助", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("help.announce", "公告", "帮助", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("help.privacy", "隐私政策", "帮助", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("earn.home", "赚钱首页", "赚钱", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("earn.invite", "邀请分享", "赚钱", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("earn.badge", "专属徽章", "赚钱", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("earn.bio", "专属简介", "赚钱", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("earn.follow", "关注官方频道", "赚钱", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    // ── 收录 / 群管 / 变现 ────────────────────────────────────
    cap("submit.index", "提交收录", "收录", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("report.private", "举报内容", "风控", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("group.search", "群内搜索", "群管", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("group.card", "群组名片", "群管", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("group.settings", "群搜索设置", "群管", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("group.security", "安全策略（稳健/严格/拉新）", "群管", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("group.welcome", "欢迎消息", "群管", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("group.captcha", "入群验证", "群管", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("group.moderation", "群管治理命令", "群管", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("group.msgrank", "今日发言榜", "群管", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("group.reload", "刷新群权限", "群管", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("group.stats", "群统计", "群管", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("group.tags", "答疑志愿者标签", "群管", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("group.tools", "群工具（投票/答题/精华/守群）", "群管", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("wallet.withdraw", "收益提现", "钱包", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("ads.center", "广告中心", "营销", CapabilityStatus::Ready, TG_MINI, MiniappPolicy::Rebuilt),
    cap("ads.keyword_price", "关键词广告查价", "营销", CapabilityStatus::Ready, TG, MiniappPolicy::Absent),
    cap("ads.coupon", "营销优惠码", "营销", CapabilityStatus::Planned, TG, MiniappPolicy::Absent),
    cap("menu.tree", "自定义子菜单", "后台", CapabilityStatus::Ready, TG_ORCH, MiniappPolicy::Absent),
    cap("menu.preview", "菜单编排预览", "后台", CapabilityStatus::Ready, TG_ORCH, MiniappPolicy::Absent),
];

/// 能力参数契约：编排页据此渲染参数控件，避免在前端重复维护枚举值。
#[derive(Debug, Clone, Copy)]
pub struct CapabilityArgOption {
    pub value: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub enum CapabilityArgSpec {
    Select(&'static [CapabilityArgOption]),
    Text(&'static str),
}

const HOT_WINDOW_OPTIONS: &[CapabilityArgOption] = &[
    CapabilityArgOption { value: "today", label: "今天" },
    CapabilityArgOption { value: "3d", label: "近三天" },
    CapabilityArgOption { value: "7d", label: "近七天" },
    CapabilityArgOption { value: "month", label: "近一月" },
    CapabilityArgOption { value: "3m", label: "近三月" },
];

const RANKING_BOARD_OPTIONS: &[CapabilityArgOption] = &[
    CapabilityArgOption { value: "newcomer", label: "新秀榜" },
    CapabilityArgOption { value: "channel", label: "频道榜" },
    CapabilityArgOption { value: "group", label: "群组榜" },
    CapabilityArgOption { value: "video", label: "内容榜" },
];

const ASSET_KIND_OPTIONS: &[CapabilityArgOption] = &[
    CapabilityArgOption { value: "group", label: "群组管理" },
    CapabilityArgOption { value: "channel", label: "频道管理" },
];

const RECHARGE_OPTIONS: &[CapabilityArgOption] = &[
    CapabilityArgOption { value: "usdt", label: "USDT (TRC20)" },
    CapabilityArgOption { value: "okpay", label: "Okpay 付款" },
];

/// 返回能力的可选参数规格；None 表示该能力无参数（编排页隐藏参数输入）。
pub fn arg_spec(id: &str) -> Option<CapabilityArgSpec> {
    match id {
        "hot.window" => Some(CapabilityArgSpec::Select(HOT_WINDOW_OPTIONS)),
        "ranking.board" => Some(CapabilityArgSpec::Select(RANKING_BOARD_OPTIONS)),
        "me.assets" => Some(CapabilityArgSpec::Select(ASSET_KIND_OPTIONS)),
        "me.recharge" => Some(CapabilityArgSpec::Select(RECHARGE_OPTIONS)),
        "discover.categories" => Some(CapabilityArgSpec::Text("分类序号（留空显示分类列表）")),
        _ => None,
    }
}

pub fn find(id: &str) -> Option<&'static Capability> {
    CAPABILITIES.iter().find(|c| c.id == id)
}

pub fn by_status(status: CapabilityStatus) -> impl Iterator<Item = &'static Capability> {
    CAPABILITIES.iter().filter(move |c| c.status == status)
}

pub fn supports(id: &str, surface: Surface) -> bool {
    find(id).is_some_and(|c| c.surfaces.contains(&surface))
}

/// 已登记但未实现的能力统一走这里，禁止各入口自行拼“敬请期待”。
pub fn planned_page(id: &str) -> Option<PageView> {
    let c = find(id)?;
    if c.status != CapabilityStatus::Planned {
        return None;
    }
    Some(
        PageView::new(
            c.title,
            format!("🚧 <b>{}</b>\n\n该能力已登记，正在按统一契约实现中。", c.title),
        )
        .with_capability(c.id)
        .with_rows(vec![vec![ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn capability_ids_are_unique() {
        let mut seen = HashSet::new();
        for c in CAPABILITIES {
            assert!(seen.insert(c.id), "duplicate capability id: {}", c.id);
        }
    }

    #[test]
    fn miniapp_frozen_ui_is_exactly_the_three_existing_areas() {
        let frozen: HashSet<_> = CAPABILITIES
            .iter()
            .filter(|c| c.miniapp == MiniappPolicy::Frozen)
            .map(|c| c.id)
            .collect();
        for id in [
            "search.keyword",
            "hot.window",
            "discover.categories",
            "ranking.overview",
            "ranking.board",
        ] {
            assert!(frozen.contains(id), "{id} should keep the existing MiniApp UI");
        }
    }

    #[test]
    fn frozen_ui_still_means_shared_capability() {
        for c in CAPABILITIES.iter().filter(|c| c.miniapp == MiniappPolicy::Frozen) {
            assert!(c.surfaces.contains(&Surface::MiniApp));
            assert!(c.surfaces.contains(&Surface::Telegram));
        }
    }

    #[test]
    fn planned_pages_are_only_rendered_for_planned_capabilities() {
        assert!(planned_page("growth.mutual_push").is_some());
        assert!(planned_page("hot.window").is_none());
        assert!(planned_page("nope").is_none());
    }
}



