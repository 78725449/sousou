//! 多节点角色配置（D03）：角色是配置，不是代码分支。
//!
//! 环境变量 `SOUSOU_NODE_ROLES`（逗号分隔）。未设置 / `all` / `node-0` = 全角色（兼容单节点）。
//! 已知角色：ingress / crawler / curator / indexer / searcher / scheduler / notifier。
//!
//! 当前落地映射（单进程流水线阶段耦合，按真实启动单元映射，不假装可拆分）：
//! - `crawler` / `curator` / `indexer` 任一 → 启动采集 worker（抓取 + 初筛 + 索引在同一流水线内）；
//! - `ingress` / `notifier` 任一 → 启动 Bot 运行时（收更新 + 出站通知 worker 共用同一 Bot 连接与 job worker）；
//! - `scheduler` → TGCred / 日报 / 收益结算 / 榜单重算等周期任务；
//! - `searcher` → 搜索 HTTP / MiniApp / 后台 API 服务。
//! 后续把 curator / indexer / notifier 拆成独立 worker 时，只需把对应分支改读各自 `enabled(role)`。

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const KNOWN_NODE_ROLES: &[&str] = &[
    "ingress",
    "crawler",
    "curator",
    "indexer",
    "searcher",
    "scheduler",
    "notifier",
];

/// 本进程采集/索引节点身份（多节点共享 catalog / lease 的稳定 key）。
pub fn collector_node_id() -> String {
    std::env::var("COLLECTOR_NODE_ID")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "node-0".to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeRoleSet {
    #[serde(default)]
    roles: BTreeSet<String>,
    #[serde(default)]
    all: bool,
}

impl Default for NodeRoleSet {
    fn default() -> Self {
        Self::all()
    }
}

impl NodeRoleSet {
    pub fn all() -> Self {
        Self {
            roles: KNOWN_NODE_ROLES.iter().map(|s| s.to_string()).collect(),
            all: true,
        }
    }
    pub fn from_csv(raw: &str) -> Self {
        let values: BTreeSet<String> = raw
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if values.is_empty() || values.contains("all") || values.contains("node-0") {
            return Self::all();
        }
        Self {
            roles: values,
            all: false,
        }
    }
    pub fn from_env() -> Self {
        match std::env::var("SOUSOU_NODE_ROLES") {
            Ok(raw) => Self::from_csv(&raw),
            Err(_) => Self::all(),
        }
    }
    pub fn enabled(&self, role: &str) -> bool {
        self.all || self.roles.contains(&role.trim().to_ascii_lowercase())
    }
    pub fn describe(&self) -> Vec<String> {
        if self.all {
            KNOWN_NODE_ROLES.iter().map(|s| s.to_string()).collect()
        } else {
            self.roles.iter().cloned().collect()
        }
    }
    pub fn start_plan(&self) -> NodeStartPlan {
        NodeStartPlan {
            crawler_workers: self.enabled("crawler")
                || self.enabled("curator")
                || self.enabled("indexer"),
            bot_runtime: self.enabled("ingress") || self.enabled("notifier"),
            scheduler: self.enabled("scheduler"),
            http_server: self.enabled("searcher"),
        }
    }
}

/// 由角色集合推导出的实际启动单元（测试与启动日志共用，避免各分支各自解释角色）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NodeStartPlan {
    pub crawler_workers: bool,
    pub bot_runtime: bool,
    pub scheduler: bool,
    pub http_server: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_node_zero_are_all_roles() {
        let all = NodeRoleSet::from_csv("");
        assert!(all.enabled("searcher") && all.enabled("crawler") && all.enabled("notifier"));
        let node0 = NodeRoleSet::from_csv("node-0");
        assert_eq!(node0.start_plan(), NodeRoleSet::all().start_plan());
        assert!(NodeRoleSet::from_csv("all").start_plan().http_server);
    }

    #[test]
    fn role_plan_separates_nodes_and_maps_coupled_stages() {
        let search_only = NodeRoleSet::from_csv("searcher").start_plan();
        assert!(search_only.http_server);
        assert!(!search_only.crawler_workers && !search_only.scheduler && !search_only.bot_runtime);

        let crawl = NodeRoleSet::from_csv("crawler").start_plan();
        assert!(crawl.crawler_workers);
        assert!(!crawl.http_server && !crawl.bot_runtime && !crawl.scheduler);

        // 当前单进程流水线：curator / indexer 映射到同一采集 worker。
        assert!(NodeRoleSet::from_csv("curator").start_plan().crawler_workers);
        assert!(NodeRoleSet::from_csv("indexer").start_plan().crawler_workers);
        // 当前 Bot 运行时同时包含 ingress 与 notifier。
        assert!(NodeRoleSet::from_csv("notifier").start_plan().bot_runtime);
        assert!(NodeRoleSet::from_csv("ingress,scheduler").start_plan().scheduler);
    }
}
