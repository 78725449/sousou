//! MTProto 账号池的**角色**概念：`ROLE_*` 常量、`AccountRole` 枚举与角色归一化。
//!
//! 由 `mtproto_pool.rs`（父模块）`mod mtproto_roles;` 挂载，再把 `pub` 项转出到
//! `sousou_crawler::mtproto_pool::*`——对外路径保持不变（`lib.rs` 不需要知道这个子模块）。
//!
//! 拆分理由（docs/code-quality-standard.md §5.3）：父文件超过 600 生产行上限，
//! 「角色」这一概念独立成文件后，父文件只剩池本体与租约编排。

use sousou_core::*;

pub const ROLE_RESIDENT: &str = "resident";
pub const ROLE_SIMILAR: &str = "similar";
pub const ROLE_EXECUTOR: &str = "executor";
pub const ROLE_EXECUTOR_RESERVED: &str = "executor_reserved";

/// 协议号角色：同一账号池按角色与租约分派，同一时刻最多持有一个租约。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountRole {
    Resident,
    Similar,
    Executor,
    ExecutorReserved,
}

impl AccountRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Resident => ROLE_RESIDENT,
            Self::Similar => ROLE_SIMILAR,
            Self::Executor => ROLE_EXECUTOR,
            Self::ExecutorReserved => ROLE_EXECUTOR_RESERVED,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            ROLE_RESIDENT => Some(Self::Resident),
            ROLE_SIMILAR => Some(Self::Similar),
            ROLE_EXECUTOR => Some(Self::Executor),
            ROLE_EXECUTOR_RESERVED => Some(Self::ExecutorReserved),
            _ => None,
        }
    }
}

pub fn normalize_account_roles(raw_roles: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in raw_roles {
        if let Some(role) = AccountRole::parse(raw) {
            let s = role.as_str().to_string();
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    if out.is_empty() {
        default_crawler_roles()
    } else {
        out
    }
}

/// 账号是否具备某角色。历史账号（`roles` 为空）默认只服务采集/相似频道。
///
/// `pub(super)`：只给父模块（`mtproto_pool`）的 slot 判定用，不作外部 API。
pub(super) fn account_has_role(account: &CrawlerAccount, role: AccountRole) -> bool {
    if account.roles.is_empty() {
        // 历史账号默认只服务采集/相似频道，不影响旧视频采集链路。
        return matches!(role, AccountRole::Resident | AccountRole::Similar);
    }
    account
        .roles
        .iter()
        .any(|r| r.eq_ignore_ascii_case(role.as_str()))
}

#[cfg(test)]
mod role_tests {
    use super::*;

    fn account(roles: Vec<&str>) -> CrawlerAccount {
        CrawlerAccount {
            id: "acc".into(),
            phone_masked: "mask".into(),
            session_path: "session".into(),
            proxy_url: None,
            status: "healthy".into(),
            flood_wait_until: None,
            joined_groups_count: 0,
            daily_joins: 0,
            total_crawled: 0,
            health_score: 100.0,
            roles: roles.into_iter().map(str::to_string).collect(),
            cooldown_until: None,
        }
    }

    #[test]
    fn parses_and_normalizes_known_roles() {
        assert_eq!(AccountRole::parse("EXECUTOR_RESERVED"), Some(AccountRole::ExecutorReserved));
        let roles = normalize_account_roles(&[
            "executor_reserved".into(),
            "executor".into(),
            "executor_reserved".into(),
            "gone".into(),
        ]);
        assert_eq!(roles, vec!["executor_reserved", "executor"]);
    }

    #[test]
    fn empty_roles_fall_back_to_legacy_resident_similar() {
        let legacy = account(vec![]);
        assert!(account_has_role(&legacy, AccountRole::Resident));
        assert!(account_has_role(&legacy, AccountRole::Similar));
        assert!(!account_has_role(&legacy, AccountRole::Executor));
    }

    #[test]
    fn explicit_roles_are_isolated() {
        let reserved = account(vec!["executor_reserved"]);
        assert!(account_has_role(&reserved, AccountRole::ExecutorReserved));
        assert!(!account_has_role(&reserved, AccountRole::Resident));
    }
}
