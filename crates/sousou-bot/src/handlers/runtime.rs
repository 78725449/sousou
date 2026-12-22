//! Bot runtime context??????????????
use super::*;

#[derive(Clone)]
pub struct BotRuntimeContext {
    pub endpoint: BotEndpointConfig,
    pub engine: Arc<SearchEngine>,
    pub group_prefixes: Vec<String>,
    pub public_base_url: Option<String>,
    pub withdraw_min_cents: i64,
    pub payment: Option<Arc<sousou_payments::PaymentService>>,
    /// 统一输入态：等待用户下一条消息的会话（充值/收录/举报等）。
    pub inputs: Arc<PendingInputs>,
    /// Last time each public group's card was refreshed from live chat activity.
    pub group_card_seen: Arc<dashmap::DashMap<i64, std::time::Instant>>,
    /// Bot 自身数字 ID（启动时 getMe 缓存），写入搜索任务台账。
    pub bot_id: i64,
    /// 品牌配置（品牌名、官方频道、备用号），所有页面文案统一取这里。
    pub brand: crate::brand::Brand,
    /// 用户克隆 BOT 的受益人/所有者；系统级 BOT 与环境变量主 BOT 为 None。
    pub owner_tg_uid: Option<i64>,
    /// 环境变量配置的主 BOT 用户名（`TELOXIDE_TOKEN` / `BOT_MATRIX_CONFIG`）。
    /// 平台级 BOT 目录由 `platform_bot_directory()` 与本值 + DB 实例实时汇总。
    pub env_bot_usernames: Vec<String>,
    /// 后台编排/测试预览：禁止签发真实 traffic token / 写事件。
    pub preview: bool,
}

impl BotRuntimeContext {
    /// 平台级 BOT 目录（env 主 BOT + DB 系统级 BOT）的唯一运行时读取入口。
    pub async fn platform_bot_directory(&self) -> crate::sub_bot::PlatformBotDirectory {
        let instances = self
            .engine
            .storage
            .list_bot_instances()
            .await
            .unwrap_or_default();
        crate::sub_bot::platform_bot_directory(&self.env_bot_usernames, &instances)
    }
}

/// ReplyKeyboardMarkup 主菜单（与 SOSO 实测底栏一致）：按稳定 key → label 单一声明，发送与解析共用。
/// 按钮被点击时 Telegram 只是把 label 当普通文本发回来，因此必须用同一来源反查能力。
pub const REPLY_KEYBOARD: &[(&str, &str, &str)] = &[
    ("home", "🏠 首页", "nav.start"),
    ("discover", "🧭 发现", "discover.categories"),
    ("me", "👤 我的", "me.overview"),
];

pub const INPUT_FIELD_PLACEHOLDER: &str = "🔍 输入关键词搜索...";

pub fn reply_keyboard_action(text: &str) -> Option<&'static str> {
    let t = text.trim();
    REPLY_KEYBOARD
        .iter()
        .find(|(_, label, _)| *label == t)
        .map(|(_, _, capability)| *capability)
}

pub fn reply_keyboard_markup() -> KeyboardMarkup {
    KeyboardMarkup::new(vec![
        REPLY_KEYBOARD
            .iter()
            .map(|(_, label, _)| KeyboardButton::new(*label))
            .collect::<Vec<_>>(),
    ])
    .resize_keyboard()
    .persistent()
    .input_field_placeholder(INPUT_FIELD_PLACEHOLDER)
}

/// 每个更新入口先取当前品牌快照：后台「系统设置 → 品牌配置」保存后无需重启 Bot。
pub(crate) fn live_ctx(mut ctx: BotRuntimeContext) -> BotRuntimeContext {
    ctx.brand = crate::brand::current();
    ctx
}

