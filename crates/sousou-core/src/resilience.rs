//! 搜索失败分类与 FailOpenPolicy（P0-4）。
//!
//! 原则（见 docs/architecture-target.md 1.2 / 阶段 7 P0-4）：
//! - 客户端错误、安全拦截、配置错误必须显式失败（fail-loud），不得用备份管线掩盖；
//! - 超时 / 来源不可用 / 内部故障允许 fail-open，交由备份检索管线返回基础结果。

use crate::error::SousouError;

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
        SousouError::NotFound(_) | SousouError::InsufficientBalance { .. } => {
            SearchFailureKind::ClientInvalidQuery
        }
        SousouError::Index(msg) if msg.to_ascii_lowercase().contains("timeout") => {
            SearchFailureKind::Timeout
        }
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
    }
}