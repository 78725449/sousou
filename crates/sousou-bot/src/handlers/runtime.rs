//! Bot 运行时上下文：单 BOT 实例共享的配置、存储与待续会话。
use super::*;

#[derive(Clone)]
pub struct BotRuntimeContext {
    pub endpoint: BotEndpointConfig,
    pub engine: Arc<SearchEngine>,
    pub group_prefixes: Vec<String>,
    pub public_base_url: Option<String>,
    pub withdraw_min_cents: i64,
    pub payment: Option<Arc<sousou_payments::PaymentService>>,
    /// 通用动作待续输入会话：提现/充值等动作自身输入流程的状态。
    pub action_sessions: Arc<crate::actions::PendingActionSessions>,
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

impl crate::context::CapabilityContext for BotRuntimeContext {
    fn engine(&self) -> &Arc<SearchEngine> {
        &self.engine
    }
    fn brand(&self) -> &crate::brand::Brand {
        &self.brand
    }
    fn bot_id(&self) -> i64 {
        self.bot_id
    }
    fn bot_username(&self) -> &str {
        &self.endpoint.username
    }
    fn profile_mode(&self) -> BotProfileMode {
        self.endpoint.profile_mode
    }
    fn public_base_url(&self) -> Option<&str> {
        self.public_base_url.as_deref()
    }
    fn withdraw_min_cents(&self) -> i64 {
        self.withdraw_min_cents
    }
    fn payment(&self) -> Option<&Arc<sousou_payments::PaymentService>> {
        self.payment.as_ref()
    }
    fn preview(&self) -> bool {
        self.preview
    }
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

pub const INPUT_FIELD_PLACEHOLDER: &str = "🔍 输入关键词搜索...";

/// 每个更新入口先取当前品牌快照：后台「系统设置 → 品牌配置」保存后无需重启 Bot。
pub(crate) fn live_ctx(mut ctx: BotRuntimeContext) -> BotRuntimeContext {
    ctx.brand = crate::brand::current();
    ctx
}

