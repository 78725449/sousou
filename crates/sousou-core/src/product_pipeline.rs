//! 产品流水线共享契约（E01）：ProductSurface / ProductPipelineConfig / 阶段报告与降级模型。
//!
//! 搜索、Bot 发现页、分类关键词、每日日报共用同一配置与阶段输出；具体策略组件只有在出现
//! 真实变体时才抽 trait，避免为了抽象而抽象。

use crate::discovery::DEFAULT_TIER_QUOTAS;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 产品展示面（配置身份，不是业务分支）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductSurface {
    Search,
    BotDiscoveryEntity,
    MiniAppCategoryKeyword,
    BotCategoryKeyword,
    DailyDigest,
    AdminCloneBots,
}

impl Default for ProductSurface {
    fn default() -> Self {
        Self::Search
    }
}

impl ProductSurface {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::BotDiscoveryEntity => "bot_discovery_entity",
            Self::MiniAppCategoryKeyword => "miniapp_category_keyword",
            Self::BotCategoryKeyword => "bot_category_keyword",
            Self::DailyDigest => "daily_digest",
            Self::AdminCloneBots => "admin_clone_bots",
        }
    }

    pub fn from_code(value: &str) -> Option<Self> {
        match value.trim() {
            "search" => Some(Self::Search),
            "bot_discovery_entity" => Some(Self::BotDiscoveryEntity),
            "miniapp_category_keyword" => Some(Self::MiniAppCategoryKeyword),
            "bot_category_keyword" => Some(Self::BotCategoryKeyword),
            "daily_digest" => Some(Self::DailyDigest),
            "admin_clone_bots" => Some(Self::AdminCloneBots),
            _ => None,
        }
    }

    /// 是否消费用户画像/历史行为做个性化排序。
    pub fn is_personalized(self) -> bool {
        matches!(
            self,
            Self::Search
                | Self::BotDiscoveryEntity
                | Self::MiniAppCategoryKeyword
                | Self::DailyDigest
        )
    }

    /// 是否使用 D/E/F/G 分层配额。
    pub fn uses_tier_quotas(self) -> bool {
        matches!(
            self,
            Self::Search | Self::BotDiscoveryEntity | Self::DailyDigest
        )
    }
}

/// 产品流水线共享配置：把原先分散的搜索召回窗口、发现页槽位/疲劳与副作用超时收口到一处。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductPipelineConfig {
    pub surface: ProductSurface,
    /// 展示面默认每页数量；搜索请求可覆盖到 max_page_size 内。
    pub page_size: usize,
    pub max_page_size: usize,
    /// D/E/F/G 配额（D→G）。
    pub tier_quotas: [usize; 4],
    /// 已看候选/主体疲劳降权。
    pub seen_penalty: f64,
    pub seen_peer_penalty: f64,
    /// 搜索候选窗口参数。
    pub recall_multiplier: usize,
    pub recall_min: usize,
    pub recall_max: usize,
    pub source_timeout_ms: u64,
    /// SideEffect 请求级超时；超时后响应继续，重副作用由持久化队列补跑。
    pub side_effect_timeout_ms: u64,
    /// 搜索快照游标保留秒数（必须小于索引删除宽限期）。
    pub cursor_ttl_secs: u64,
    pub max_cursor_packs: usize,
}

impl ProductPipelineConfig {
    /// 所有产品面的共同默认；再按 surface 覆写少量差异。
    pub fn for_surface(surface: ProductSurface, tier_quotas: [usize; 4]) -> Self {
        Self {
            surface,
            page_size: 10,
            max_page_size: 30,
            tier_quotas,
            seen_penalty: 0.35,
            seen_peer_penalty: 0.6,
            recall_multiplier: 8,
            recall_min: 80,
            recall_max: 400,
            source_timeout_ms: 1500,
            side_effect_timeout_ms: std::env::var("SIDE_EFFECT_TIMEOUT_MS")
                .ok()
                .and_then(|v| v.trim().parse::<u64>().ok())
                .filter(|ms| *ms > 0)
                .unwrap_or(100),
            cursor_ttl_secs: crate::search_cursor::search_cursor_ttl_secs(),
            max_cursor_packs: crate::search_cursor::search_cursor_max_packs(),
        }
    }

    pub fn search() -> Self {
        Self::for_surface(ProductSurface::Search, DEFAULT_TIER_QUOTAS)
    }

    pub fn bot_discovery(tier_quotas: [usize; 4]) -> Self {
        Self::for_surface(ProductSurface::BotDiscoveryEntity, tier_quotas)
    }

    pub fn daily_digest(tier_quotas: [usize; 4]) -> Self {
        Self::for_surface(ProductSurface::DailyDigest, tier_quotas)
    }

    pub fn category_keyword(surface: ProductSurface) -> Self {
        Self::for_surface(surface, DEFAULT_TIER_QUOTAS)
    }

    pub fn with_page_size(mut self, page_size: usize) -> Self {
        self.page_size = page_size.max(1);
        self
    }

    pub fn with_tier_quotas(mut self, tier_quotas: [usize; 4]) -> Self {
        self.tier_quotas = tier_quotas;
        self
    }

    pub fn recall_limit(&self, page: usize, page_size: usize) -> usize {
        (page * page_size * self.recall_multiplier).clamp(self.recall_min, self.recall_max)
    }

    /// 一次搜索会话的候选池大小：按配置上限一次性召回并在快照内物化，后续翻页不重算。
    pub fn snapshot_recall_limit(&self, page_size: usize) -> usize {
        let pages_at_cap = self.recall_max.div_ceil(page_size.max(1)).max(1);
        self.recall_limit(pages_at_cap, page_size)
    }

    pub fn cursor_ttl(&self) -> Duration {
        Duration::from_secs(self.cursor_ttl_secs.max(1))
    }
}

impl Default for ProductPipelineConfig {
    fn default() -> Self {
        Self::search()
    }
}

/// 统一降级契约：搜索 / 发现 / 日报都用同一 bool + reason 表示，不各自造标记。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineDegradation {
    #[serde(default)]
    pub degraded: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

impl PipelineDegradation {
    pub fn healthy() -> Self {
        Self {
            degraded: false,
            reason: None,
        }
    }

    pub fn degraded(reason: impl Into<String>) -> Self {
        let reason = reason.into();
        let reason = reason.trim();
        Self {
            degraded: true,
            reason: if reason.is_empty() {
                None
            } else {
                Some(reason.to_string())
            },
        }
    }

    pub fn from_reason(reason: Option<String>) -> Self {
        match reason.filter(|r| !r.trim().is_empty()) {
            Some(r) => Self::degraded(r),
            None => Self::healthy(),
        }
    }
}

/// 统一阶段输出：输入/输出数量与耗时（搜索、发现、日报、分类关键词共用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineStageMetric {
    pub stage: String,
    pub input: usize,
    pub output: usize,
    pub elapsed_us: u64,
}

impl PipelineStageMetric {
    pub fn new(
        stage: impl Into<String>,
        input: usize,
        output: usize,
        elapsed_us: u64,
    ) -> Self {
        Self {
            stage: stage.into(),
            input,
            output,
            elapsed_us,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductPipelineReport {
    pub surface: ProductSurface,
    pub degradation: PipelineDegradation,
    #[serde(default)]
    pub stages: Vec<PipelineStageMetric>,
    #[serde(default = "Utc::now")]
    pub generated_at: chrono::DateTime<Utc>,
}

impl ProductPipelineReport {
    pub fn healthy(surface: ProductSurface) -> Self {
        Self {
            surface,
            degradation: PipelineDegradation::healthy(),
            stages: Vec::new(),
            generated_at: Utc::now(),
        }
    }

    pub fn degraded(surface: ProductSurface, reason: impl Into<String>) -> Self {
        Self {
            surface,
            degradation: PipelineDegradation::degraded(reason),
            stages: Vec::new(),
            generated_at: Utc::now(),
        }
    }

    pub fn new(surface: ProductSurface, degradation: PipelineDegradation) -> Self {
        Self {
            surface,
            degradation,
            stages: Vec::new(),
            generated_at: Utc::now(),
        }
    }

    pub fn with_stage(
        mut self,
        stage: impl Into<String>,
        input: usize,
        output: usize,
        elapsed_us: u64,
    ) -> Self {
        self.stages
            .push(PipelineStageMetric::new(stage, input, output, elapsed_us));
        self
    }
}

impl Default for ProductPipelineReport {
    fn default() -> Self {
        Self::healthy(ProductSurface::Search)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_cover_known_product_entries_and_round_trip() {
        let all = [
            ProductSurface::Search,
            ProductSurface::BotDiscoveryEntity,
            ProductSurface::MiniAppCategoryKeyword,
            ProductSurface::BotCategoryKeyword,
            ProductSurface::DailyDigest,
            ProductSurface::AdminCloneBots,
        ];
        for surface in all {
            assert_eq!(ProductSurface::from_code(surface.as_str()), Some(surface));
        }
        assert!(ProductSurface::Search.uses_tier_quotas());
        assert!(ProductSurface::BotDiscoveryEntity.uses_tier_quotas());
        assert!(ProductSurface::DailyDigest.uses_tier_quotas());
        assert!(!ProductSurface::MiniAppCategoryKeyword.uses_tier_quotas());
        assert!(ProductSurface::MiniAppCategoryKeyword.is_personalized());
    }

    #[test]
    fn shared_config_builds_surface_defaults_and_search_budget() {
        let search = ProductPipelineConfig::search();
        assert_eq!(search.surface, ProductSurface::Search);
        assert_eq!(search.max_page_size, 30);
        assert!(search.recall_limit(1, 10) >= search.recall_min);
        assert_eq!(search.cursor_ttl_secs, crate::search_cursor::search_cursor_ttl_secs());

        let discovery = ProductPipelineConfig::bot_discovery([1, 2, 3, 4]);
        assert_eq!(discovery.surface, ProductSurface::BotDiscoveryEntity);
        assert_eq!(discovery.tier_quotas, [1, 2, 3, 4]);
        assert!(discovery.seen_penalty < 1.0);
    }

    #[test]
    fn degradation_and_report_keep_unified_shape() {
        let healthy = PipelineDegradation::healthy();
        assert!(!healthy.degraded && healthy.reason.is_none());
        let degraded = PipelineDegradation::degraded("rankings_unavailable");
        assert!(degraded.degraded);
        assert_eq!(degraded.reason.as_deref(), Some("rankings_unavailable"));
        let report = ProductPipelineReport::new(ProductSurface::BotDiscoveryEntity, degraded)
            .with_stage("slot", 20, 10, 42);
        assert_eq!(report.surface, ProductSurface::BotDiscoveryEntity);
        assert_eq!(report.stages.len(), 1);
        assert_eq!(report.stages[0].output, 10);
    }
}
