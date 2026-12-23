//! RI-02：适配器健康与熔断契约。
//!
//! 单一事实源：`adapter_health`（多节点共享状态行）。所有状态转移由本文件的纯函数完成，
//! Memory / PostgreSQL 只负责原子读写，不各自实现一套阈值逻辑。
//! 采用 `healthy / open / half_open` 三态：连续失败达到阈值进入 open；冷却结束只放行
//! 一个半开探针；探针成功恢复 healthy，失败重新 open；支持人工 reset。

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

pub const ADAPTER_HEALTH_DEFAULT_FAILURE_THRESHOLD: u32 = 3;
pub const ADAPTER_HEALTH_DEFAULT_COOLDOWN_SECS: i64 = 60;
pub const ADAPTER_HEALTH_DEFAULT_PROBE_LEASE_SECS: i64 = 30;
pub const ADAPTER_HEALTH_LAST_ERROR_MAX_CHARS: usize = 512;

/// 组装统一适配器键：`<domain>:<adapter>`（如 `source:third_party_bot`、`fetch:web_mirror`）。
pub fn adapter_health_key(domain: &str, id: &str) -> String {
    format!(
        "{}:{}",
        domain.trim().to_ascii_lowercase(),
        id.trim().to_ascii_lowercase()
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterHealthState {
    Healthy,
    Open,
    HalfOpen,
}

impl AdapterHealthState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Open => "open",
            Self::HalfOpen => "half_open",
        }
    }

    pub fn from_code(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "healthy" => Some(Self::Healthy),
            "open" => Some(Self::Open),
            "half_open" => Some(Self::HalfOpen),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterHealthPolicy {
    pub failure_threshold: u32,
    pub cooldown_secs: i64,
    pub probe_lease_secs: i64,
}

impl Default for AdapterHealthPolicy {
    fn default() -> Self {
        Self {
            failure_threshold: ADAPTER_HEALTH_DEFAULT_FAILURE_THRESHOLD,
            cooldown_secs: ADAPTER_HEALTH_DEFAULT_COOLDOWN_SECS,
            probe_lease_secs: ADAPTER_HEALTH_DEFAULT_PROBE_LEASE_SECS,
        }
    }
}

impl AdapterHealthPolicy {
    /// 环境配置：ADAPTER_HEALTH_FAILURE_THRESHOLD / ADAPTER_HEALTH_COOLDOWN_SECS /
    /// ADAPTER_HEALTH_PROBE_LEASE_SECS；非法值回退默认并至少为 1。
    pub fn from_env() -> Self {
        let failure_threshold = std::env::var("ADAPTER_HEALTH_FAILURE_THRESHOLD")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(ADAPTER_HEALTH_DEFAULT_FAILURE_THRESHOLD);
        let cooldown_secs = std::env::var("ADAPTER_HEALTH_COOLDOWN_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(ADAPTER_HEALTH_DEFAULT_COOLDOWN_SECS);
        let probe_lease_secs = std::env::var("ADAPTER_HEALTH_PROBE_LEASE_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(ADAPTER_HEALTH_DEFAULT_PROBE_LEASE_SECS);
        Self {
            failure_threshold,
            cooldown_secs,
            probe_lease_secs,
        }
    }
}

/// 一个适配器的共享健康状态（`adapter_health` 行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterHealth {
    pub adapter_key: String,
    pub state: AdapterHealthState,
    pub consecutive_failures: u32,
    pub total_successes: u64,
    pub total_failures: u64,
    pub last_error: String,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_failure_at: Option<DateTime<Utc>>,
    pub circuit_open_until: Option<DateTime<Utc>>,
    pub probe_until: Option<DateTime<Utc>>,
    pub probe_owner: String,
    pub last_node: String,
    pub version: i64,
    pub updated_at: Option<DateTime<Utc>>,
}

impl Default for AdapterHealth {
    fn default() -> Self {
        Self::new("")
    }
}

impl AdapterHealth {
    pub fn new(adapter_key: impl Into<String>) -> Self {
        Self {
            adapter_key: adapter_key.into(),
            state: AdapterHealthState::Healthy,
            consecutive_failures: 0,
            total_successes: 0,
            total_failures: 0,
            last_error: String::new(),
            last_success_at: None,
            last_failure_at: None,
            circuit_open_until: None,
            probe_until: None,
            probe_owner: String::new(),
            last_node: String::new(),
            version: 0,
            updated_at: None,
        }
    }

    pub fn is_open_at(&self, now: DateTime<Utc>) -> bool {
        self.state == AdapterHealthState::Open
            && self.circuit_open_until.is_some_and(|until| until > now)
    }
}

/// 一次调用准入结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdapterCallDecision {
    /// 正常放行。
    Allow,
    /// 冷却结束后的半开探针（多节点只会放行一个，probe_until 为探针租约）。
    Probe,
    /// 熔断打开或已有探针在飞，跳过实际调用。
    Skip { retry_after: Option<DateTime<Utc>> },
}

impl AdapterCallDecision {
    pub fn is_allowed(&self) -> bool {
        !matches!(self, Self::Skip { .. })
    }
}
/// 状态转移：开始调用前由 `begin_adapter_call` 在行锁/写锁内调用。
pub fn adapter_health_on_begin(
    health: &mut AdapterHealth,
    node_id: &str,
    policy: &AdapterHealthPolicy,
    now: DateTime<Utc>,
) -> AdapterCallDecision {
    match health.state {
        AdapterHealthState::Healthy => AdapterCallDecision::Allow,
        AdapterHealthState::Open => {
            if let Some(until) = health.circuit_open_until.filter(|until| *until > now) {
                return AdapterCallDecision::Skip {
                    retry_after: Some(until),
                };
            }
            if let Some(until) = health.probe_until.filter(|until| *until > now) {
                return AdapterCallDecision::Skip {
                    retry_after: Some(until),
                };
            }
            claim_half_open_probe(health, node_id, policy, now)
        }
        AdapterHealthState::HalfOpen => {
            if let Some(until) = health.probe_until.filter(|until| *until > now) {
                return AdapterCallDecision::Skip {
                    retry_after: Some(until),
                };
            }
            // 上一个探针租约过期（节点崩溃或未回写）→ 允许下一个节点接管探针。
            claim_half_open_probe(health, node_id, policy, now)
        }
    }
}

fn claim_half_open_probe(
    health: &mut AdapterHealth,
    node_id: &str,
    policy: &AdapterHealthPolicy,
    now: DateTime<Utc>,
) -> AdapterCallDecision {
    let lease = policy.probe_lease_secs.max(1);
    health.state = AdapterHealthState::HalfOpen;
    health.probe_until = Some(now + Duration::seconds(lease));
    health.probe_owner = node_id.to_string();
    health.last_node = node_id.to_string();
    health.updated_at = Some(now);
    health.version = health.version.saturating_add(1);
    AdapterCallDecision::Probe
}

/// 状态转移：调用完成后的成功/失败回写。
pub fn adapter_health_on_finish(
    health: &mut AdapterHealth,
    node_id: &str,
    success: bool,
    error: Option<&str>,
    policy: &AdapterHealthPolicy,
    now: DateTime<Utc>,
) {
    let probe_owner = health.state == AdapterHealthState::HalfOpen && health.probe_owner == node_id;
    health.last_node = node_id.to_string();
    health.updated_at = Some(now);
    health.version = health.version.saturating_add(1);

    if success {
        health.total_successes = health.total_successes.saturating_add(1);
        health.last_success_at = Some(now);
        if health.state == AdapterHealthState::Healthy {
            health.consecutive_failures = 0;
            health.last_error.clear();
        } else if probe_owner {
            health.state = AdapterHealthState::Healthy;
            health.consecutive_failures = 0;
            health.last_error.clear();
            health.circuit_open_until = None;
            health.probe_until = None;
            health.probe_owner.clear();
        }
        // 非探针的迟到成功不回写 Open/HalfOpen，避免多节点旧请求提前关闭熔断。
        return;
    }

    health.total_failures = health.total_failures.saturating_add(1);
    health.consecutive_failures = health.consecutive_failures.saturating_add(1);
    health.last_failure_at = Some(now);
    health.last_error = error
        .unwrap_or("")
        .chars()
        .take(ADAPTER_HEALTH_LAST_ERROR_MAX_CHARS)
        .collect();

    if health.state == AdapterHealthState::Healthy
        && health.consecutive_failures >= policy.failure_threshold.max(1)
    {
        open_circuit(health, policy, now);
    } else if probe_owner {
        open_circuit(health, policy, now);
    }
}

fn open_circuit(health: &mut AdapterHealth, policy: &AdapterHealthPolicy, now: DateTime<Utc>) {
    health.state = AdapterHealthState::Open;
    health.circuit_open_until = Some(now + Duration::seconds(policy.cooldown_secs.max(1)));
    health.probe_until = None;
    health.probe_owner.clear();
}

/// 人工恢复：回到 healthy 并清空熔断/探针/错误。
pub fn adapter_health_reset(health: &mut AdapterHealth, node_id: &str, now: DateTime<Utc>) {
    health.state = AdapterHealthState::Healthy;
    health.consecutive_failures = 0;
    health.last_error.clear();
    health.circuit_open_until = None;
    health.probe_until = None;
    health.probe_owner.clear();
    health.last_node = node_id.to_string();
    health.updated_at = Some(now);
    health.version = health.version.saturating_add(1);
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn policy() -> AdapterHealthPolicy {
        AdapterHealthPolicy {
            failure_threshold: 2,
            cooldown_secs: 60,
            probe_lease_secs: 30,
        }
    }

    fn at(second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 23, 0, 0, 0).unwrap() + Duration::seconds(second as i64)
    }

    #[test]
    fn failures_open_circuit_and_cooldown_allows_single_probe() {
        let p = policy();
        let mut h = AdapterHealth::new("source:test");
        assert_eq!(adapter_health_on_begin(&mut h, "node-a", &p, at(0)), AdapterCallDecision::Allow);
        adapter_health_on_finish(&mut h, "node-a", false, Some("timeout"), &p, at(1));
        assert_eq!(h.state, AdapterHealthState::Healthy);
        adapter_health_on_finish(&mut h, "node-a", false, Some("boom"), &p, at(2));
        assert_eq!(h.state, AdapterHealthState::Open);
        assert_eq!(h.consecutive_failures, 2);
        assert_eq!(h.circuit_open_until, Some(at(62)));

        assert_eq!(
            adapter_health_on_begin(&mut h, "node-a", &p, at(10)),
            AdapterCallDecision::Skip { retry_after: Some(at(62)) }
        );

        let first = adapter_health_on_begin(&mut h, "node-a", &p, at(63));
        assert_eq!(first, AdapterCallDecision::Probe);
        assert_eq!(h.state, AdapterHealthState::HalfOpen);
        let second = adapter_health_on_begin(&mut h, "node-b", &p, at(63));
        assert_eq!(second, AdapterCallDecision::Skip { retry_after: Some(at(93)) });

        adapter_health_on_finish(&mut h, "node-a", true, None, &p, at(64));
        assert_eq!(h.state, AdapterHealthState::Healthy);
        assert_eq!(h.consecutive_failures, 0);
        assert!(h.last_error.is_empty());
        assert_eq!(h.circuit_open_until, None);
        assert_eq!(h.version, 4);
    }

    #[test]
    fn probe_failure_reopens_and_manual_reset_clears_state() {
        let p = policy();
        let mut h = AdapterHealth::new("fetch:test");
        adapter_health_on_finish(&mut h, "a", false, Some("e1"), &p, at(1));
        adapter_health_on_finish(&mut h, "a", false, Some("e2"), &p, at(2));
        assert_eq!(h.state, AdapterHealthState::Open);
        assert_eq!(adapter_health_on_begin(&mut h, "a", &p, at(63)), AdapterCallDecision::Probe);
        adapter_health_on_finish(&mut h, "a", false, Some("probe failed"), &p, at(64));
        assert_eq!(h.state, AdapterHealthState::Open);
        assert_eq!(h.circuit_open_until, Some(at(124)));
        assert_eq!(h.last_error, "probe failed");

        adapter_health_reset(&mut h, "admin", at(70));
        assert_eq!(h.state, AdapterHealthState::Healthy);
        assert_eq!(h.consecutive_failures, 0);
        assert!(h.last_error.is_empty());
        assert_eq!(adapter_health_on_begin(&mut h, "a", &p, at(70)), AdapterCallDecision::Allow);
    }

    #[test]
    fn stale_success_does_not_close_an_open_circuit() {
        let p = policy();
        let mut h = AdapterHealth::new("source:stale");
        adapter_health_on_finish(&mut h, "a", false, Some("a"), &p, at(1));
        adapter_health_on_finish(&mut h, "a", false, Some("b"), &p, at(2));
        assert_eq!(h.state, AdapterHealthState::Open);
        adapter_health_on_finish(&mut h, "b", true, None, &p, at(3));
        assert_eq!(h.state, AdapterHealthState::Open);
        assert_eq!(h.total_successes, 1);
    }
}