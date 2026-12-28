//! 能力层上下文契约（中性）：能力插件只依赖这个 trait，不接触 Telegram endpoint/token。
//!
//! `BotRuntimeContext` 定义在本文件（能力层契约旁）并实现该 trait；接入层/编排层
//! 照常使用具体字段，能力插件与动作 handler 只经 `&dyn CapabilityContext` 取运行时信息。

use std::sync::Arc;

use sousou_core::{BotEndpointConfig, BotProfileMode};
use sousou_index::SearchEngine;

use crate::brand::Brand;

/// Bot 运行时上下文：单 BOT 实例共享的配置、存储与待续会话。
///
/// 由 `crate::handlers::BotRuntimeContext` 重新导出，全 crate 既有引用路径不变。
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
    /// 品牌（品牌名、官方频道、菜单按钮文案）：来自该 BOT 的菜单，所有页面文案统一取这里。
    pub brand: Brand,
    /// 用户克隆 BOT 的受益人/所有者；系统级 BOT 与环境变量主 BOT 为 None。
    pub owner_tg_uid: Option<i64>,
    /// 环境变量配置的主 BOT 用户名（`TELOXIDE_TOKEN` / `BOT_MATRIX_CONFIG`）。
    /// 平台级 BOT 目录由 `platform_bot_directory()` 与本值 + DB 实例实时汇总。
    pub env_bot_usernames: Vec<String>,
    /// 后台编排/测试预览：禁止签发真实 traffic token / 写事件。
    pub preview: bool,
    /// 预览/模拟时固定渲染该菜单；None 按 BOT 绑定解析
    /// （BOT → `bot_menu_bindings` → `menus` → 品牌，见 `crate::menu::resolve_effective_menu`）。
    pub pinned_menu_id: Option<i64>,
}

#[async_trait::async_trait]
impl CapabilityContext for BotRuntimeContext {
    fn storage(&self) -> &dyn sousou_core::StorageRepository {
        self.engine.storage.as_ref()
    }
    fn engine(&self) -> &Arc<SearchEngine> {
        &self.engine
    }
    fn brand(&self) -> &Brand {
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
    fn companion_bot_username(&self) -> Option<&str> {
        self.endpoint.companion_bot_username.as_deref()
    }
    fn owner_tg_uid(&self) -> Option<i64> {
        self.owner_tg_uid
    }
    fn action_sessions(&self) -> &Arc<crate::actions::PendingActionSessions> {
        &self.action_sessions
    }
    fn group_prefixes(&self) -> &[String] {
        &self.group_prefixes
    }
    fn group_card_seen(&self) -> &Arc<dashmap::DashMap<i64, std::time::Instant>> {
        &self.group_card_seen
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
    async fn search(&self, req: sousou_core::SearchRequest) -> sousou_core::Result<sousou_core::SearchResponse> {
        self.engine.search(req).await
    }
    async fn build_peer_preview_for(
        &self,
        peer_id: i64,
        bot_profile: BotProfileMode,
    ) -> sousou_core::Result<sousou_core::PeerPreviewCard> {
        self.engine.build_peer_preview_for(peer_id, bot_profile).await
    }
}

#[async_trait::async_trait]
pub trait CapabilityContext: Send + Sync {
    /// 能力层唯一该用的存储入口：只暴露 `StorageRepository`（端口），
    /// 而不是整个 `SearchEngine`（后者还带着索引/流水线/权重等编排细节）。
    /// 新增能力不得直接 `engine()` 取实现细节；见 docs/code-quality-standard.md §3.6。
    fn storage(&self) -> &dyn sousou_core::StorageRepository;
    /// 窄端口：能力层执行搜索走这里，不直接拿 `SearchEngine`。
    async fn search(&self, req: sousou_core::SearchRequest) -> sousou_core::Result<sousou_core::SearchResponse>;
    /// 窄端口：能力层取主体详情卡走这里，不直接拿 `SearchEngine`。
    async fn build_peer_preview_for(
        &self,
        peer_id: i64,
        bot_profile: BotProfileMode,
    ) -> sousou_core::Result<sousou_core::PeerPreviewCard>;
    /// 编排层便利入口：**保留给编排/接入层**（`handlers` / `menu`）。
    /// 能力层（`features/`）不得再新增对它的调用 —— 用 `storage()` 代替。
    fn engine(&self) -> &Arc<SearchEngine>;
    fn brand(&self) -> &Brand;
    fn bot_id(&self) -> i64;
    fn bot_username(&self) -> &str;
    fn profile_mode(&self) -> BotProfileMode;
    /// 伴侣 BOT 用户名（若该实例配置了伴侣 BOT）。
    fn companion_bot_username(&self) -> Option<&str>;
    /// 用户克隆 BOT 的受益人/所有者；系统级 BOT 为 None。
    fn owner_tg_uid(&self) -> Option<i64>;
    /// 通用动作待续输入会话（提现/充值等输入流程）。
    fn action_sessions(&self) -> &Arc<crate::actions::PendingActionSessions>;
    /// 群搜索触发前缀列表。
    fn group_prefixes(&self) -> &[String];
    /// 每个公开群最近一次卡片刷新时间。
    fn group_card_seen(&self) -> &Arc<dashmap::DashMap<i64, std::time::Instant>>;
    fn public_base_url(&self) -> Option<&str>;
    fn withdraw_min_cents(&self) -> i64;
    fn payment(&self) -> Option<&Arc<sousou_payments::PaymentService>>;
    fn preview(&self) -> bool;
}
