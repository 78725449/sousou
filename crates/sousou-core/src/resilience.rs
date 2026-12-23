//! 搜索失败分类与 FailOpenPolicy（P0-4）。
//!
//! 原则（见 docs/architecture-target.md 1.2 / 阶段 7 P0-4）：
//! - 客户端错误、安全拦截、配置错误必须显式失败（fail-loud），不得用备份管线掩盖；
//! - 超时 / 来源不可用 / 内部故障允许 fail-open，交由备份检索管线返回基础结果。

use crate::error::SousouError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SearchFailureKind {
    /// 客户端请求无效（参数/查询非法、余额不足等）。
    ClientInvalidQuery,
    /// 安全拦截：不可降级、不可绕过。
    SafetyBlocked,
    /// 超时。
    Timeout,
    /// 存储/候选源不可用。
    SourceUnavailable,
    /// 配置错误（程序性/部署性）：必须报警。
    Config,
    /// 其它内部错误。
    Internal,
}

impl SearchFailureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClientInvalidQuery => "client_invalid_query",
            Self::SafetyBlocked => "safety_blocked",
            Self::Timeout => "timeout",
            Self::SourceUnavailable => "source_unavailable",
            Self::Config => "config",
            Self::Internal => "internal",
        }
    }
}

/// 失败分类：按错误类型映射到稳定的类别（用于指标/SLO 与 fail-open 决策）。
pub fn classify_search_error(err: &SousouError) -> SearchFailureKind {
    match err {
        SousouError::SafetyBlocked(_) => SearchFailureKind::SafetyBlocked,
        SousouError::Config(_) => SearchFailureKind::Config,
        SousouError::Storage(_) => SearchFailureKind::SourceUnavailable,
        SousouError::InvalidCursor(_) | SousouError::NotFound(_) | SousouError::InsufficientBalance { .. } => {
            SearchFailureKind::ClientInvalidQuery
        }
        SousouError::Index(msg) if msg.to_ascii_lowercase().contains("timeout") => {
            SearchFailureKind::Timeout
        }
        SousouError::AdapterUnavailable(_) => SearchFailureKind::SourceUnavailable,
        SousouError::Crawler(_) | SousouError::Index(_) | SousouError::Internal(_) => {
            SearchFailureKind::Internal
        }
    }
}

/// FailOpenPolicy：只有可降级的失败类允许走备份管线。
pub fn fail_open_policy(kind: SearchFailureKind) -> bool {
    matches!(
        kind,
        SearchFailureKind::Timeout | SearchFailureKind::SourceUnavailable | SearchFailureKind::Internal
    )
}

/// P0-3 QualityFactor：按可调宽度自适应降载（延迟 / 降级升高 → 收窄召回，恢复后回升）。
/// 默认只观测不改变宽度（`SEARCH_QUALITY_FACTOR_ENABLED=1` 才启用）；不是全局搜索总闸。
/// B05: snapshot of one independent resource pool (embedding calls / remote leaf calls).
/// Pools are separate from the search request gate: they only bound external resource use.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourcePoolMetrics {
    pub limit: usize,
    pub available: usize,
    pub in_flight: usize,
    pub waiting: usize,
    pub acquired_total: u64,
    pub waits_total: u64,
    pub max_wait_ms: u64,
}

#[derive(Debug)]
pub struct QualityFactor {
    enabled: bool,
    target_latency_ms: u64,
    ewma_latency_ms: std::sync::atomic::AtomicU64,
    factor_bps: std::sync::atomic::AtomicU32,
    observations: std::sync::atomic::AtomicU64,
    degraded_observations: std::sync::atomic::AtomicU64,
    overload_observations: std::sync::atomic::AtomicU64,
}

impl QualityFactor {
    pub fn from_env() -> Self {
        let enabled = std::env::var("SEARCH_QUALITY_FACTOR_ENABLED")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
            .unwrap_or(false);
        let target_latency_ms = std::env::var("SEARCH_QUALITY_TARGET_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(800);
        Self::new(enabled, target_latency_ms)
    }

    pub fn new(enabled: bool, target_latency_ms: u64) -> Self {
        Self {
            enabled,
            target_latency_ms: target_latency_ms.max(1),
            ewma_latency_ms: std::sync::atomic::AtomicU64::new(0),
            factor_bps: std::sync::atomic::AtomicU32::new(10_000),
            observations: std::sync::atomic::AtomicU64::new(0),
            degraded_observations: std::sync::atomic::AtomicU64::new(0),
            overload_observations: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub fn observe(&self, latency_ms: u64, degraded: bool) {
        use std::sync::atomic::Ordering;
        let prev = self.ewma_latency_ms.load(Ordering::Relaxed);
        let next = if prev == 0 {
            latency_ms
        } else {
            (prev.saturating_mul(9).saturating_add(latency_ms)) / 10
        };
        self.ewma_latency_ms.store(next, Ordering::Relaxed);
        self.observations.fetch_add(1, Ordering::Relaxed);
        if degraded {
            self.degraded_observations.fetch_add(1, Ordering::Relaxed);
        }
        let target = self.target_latency_ms;
        if degraded || next > target {
            self.overload_observations.fetch_add(1, Ordering::Relaxed);
        }
        if !self.enabled {
            return;
        }
        let bps = if degraded || next > target.saturating_mul(2) {
            5_000
        } else if next > target {
            7_500
        } else {
            10_000
        };
        self.factor_bps.store(bps, Ordering::Relaxed);
    }

    /// 召回宽度倍率（0.5 ~ 1.0）。
    pub fn multiplier(&self) -> f64 {
        self.factor_bps.load(std::sync::atomic::Ordering::Relaxed) as f64 / 10_000.0
    }

    pub fn observed_latency_ms(&self) -> u64 {
        self.ewma_latency_ms.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn target_latency_ms(&self) -> u64 {
        self.target_latency_ms
    }

    pub fn observations(&self) -> u64 {
        self.observations.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn degraded_observations(&self) -> u64 {
        self.degraded_observations
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn overload_observations(&self) -> u64 {
        self.overload_observations
            .load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_safety_and_config_failures_never_fail_open() {
        for kind in [
            SearchFailureKind::ClientInvalidQuery,
            SearchFailureKind::SafetyBlocked,
            SearchFailureKind::Config,
        ] {
            assert!(!fail_open_policy(kind), "{kind:?} must fail loud");
        }
        for kind in [
            SearchFailureKind::Timeout,
            SearchFailureKind::SourceUnavailable,
            SearchFailureKind::Internal,
        ] {
            assert!(fail_open_policy(kind), "{kind:?} should fail open");
        }
    }

    #[test]
    fn quality_factor_is_shadow_only_by_default_and_narrows_when_enabled() {
        let shadow = QualityFactor::new(false, 800);
        shadow.observe(5_000, true);
        assert_eq!(shadow.multiplier(), 1.0);
        assert_eq!(shadow.observed_latency_ms(), 5_000);

        let enabled = QualityFactor::new(true, 800);
        enabled.observe(1_000, false);
        assert!((enabled.multiplier() - 0.75).abs() < f64::EPSILON);
        enabled.observe(2_000, true);
        assert!((enabled.multiplier() - 0.5).abs() < f64::EPSILON);
        for _ in 0..80 {
            enabled.observe(100, false);
        }
        assert!((enabled.multiplier() - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn errors_are_classified_by_family() {
        assert_eq!(
            classify_search_error(&SousouError::SafetyBlocked("csam".into())),
            SearchFailureKind::SafetyBlocked
        );
        assert_eq!(classify_search_error(&SousouError::Config("bad".into())), SearchFailureKind::Config);
        assert_eq!(
            classify_search_error(&SousouError::Storage("down".into())),
            SearchFailureKind::SourceUnavailable
        );
        assert_eq!(
            classify_search_error(&SousouError::Index("search timeout".into())),
            SearchFailureKind::Timeout
        );
        assert_eq!(
            classify_search_error(&SousouError::Internal("boom".into())),
            SearchFailureKind::Internal
        );
        assert_eq!(
            classify_search_error(&SousouError::NotFound("x".into())),
            SearchFailureKind::ClientInvalidQuery
        );
        assert_eq!(
            classify_search_error(&SousouError::InvalidCursor("expired".into())),
            SearchFailureKind::ClientInvalidQuery
        );
    }
    #[test]
    fn quality_factor_counts_observations_and_overload_in_shadow_mode() {
        let shadow = QualityFactor::new(false, 800);
        shadow.observe(1_000, false);
        shadow.observe(2_000, true);
        assert_eq!(shadow.observations(), 2);
        assert_eq!(shadow.degraded_observations(), 1);
        assert_eq!(shadow.overload_observations(), 2);
        assert_eq!(shadow.multiplier(), 1.0);
        assert!(!shadow.enabled());
    }
}