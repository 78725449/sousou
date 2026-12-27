//! 多节点角色配置（D03）：角色是配置，不是代码分支。
//!
//! 环境变量 `SOUSOU_NODE_ROLES`（逗号分隔）。未设置 / `all` / `node-0` = 全角色（兼容单节点）。
//! 已知角色：ingress / crawler / curator / indexer / searcher / scheduler / notifier。
//!
//! 落地映射（2026-12-27，C-5 起三角色拆分）：
//! - `crawler` → 采集 worker（crawl 任务 + 刷新 + 关键词发现 + 协议号清扫 + 节点心跳）
//! - `curator` → 周期复检循环（`rereview_all`；间隔 `CURATION_REREVIEW_INTERVAL_SECS`，0=关闭）
//! - `indexer` → 索引 janitor（物理删除回收 + catalog 历史裁剪 + `crawl_sync_changes` TTL）
//! - `ingress` / `notifier` 任一 → Bot 运行时（收更新 + 出站通知 worker 共用 Bot 连接与 job worker）
//! - `scheduler` → TGCred / 日报 / 收益结算 / 榜单重算等周期任务
//! - `searcher` → 搜索 HTTP / MiniApp / 后台 API 服务
//!
//! 单进程流水线（采集 → 初筛 → 发布）仍在一个 worker 内完成：把三者拆给不同节点是部署选择，
//! 拆开时每个角色只做自己那一层（例如 `curator` 节点只跑复检，不领取 crawl 任务）。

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
            crawl_workers: self.enabled("crawler"),
            curator_loop: self.enabled("curator"),
            index_janitor: self.enabled("indexer"),
            bot_runtime: self.enabled("ingress") || self.enabled("notifier"),
            scheduler: self.enabled("scheduler"),
            http_server: self.enabled("searcher"),
        }
    }
}

/// 由角色集合推导出的实际启动单元（测试与启动日志共用，避免各分支各自解释角色）。
///
/// C-5（2026-12-27）：`crawler` / `curator` / `indexer` 从「同一个 crawler_workers」拆成三个
/// 独立布尔——节点可以只跑复检（`curator`）或只跑索引 janitor（`indexer`）而不领取 crawl 任务。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NodeStartPlan {
    /// `crawler`：采集 worker（crawl 任务 + 刷新 + 关键词发现 + 协议号清扫 + 节点心跳）。
    pub crawl_workers: bool,
    /// `curator`：周期复检循环（`rereview_all`，受 `CURATION_REREVIEW_INTERVAL_SECS` 控制）。
    pub curator_loop: bool,
    /// `indexer`：索引 janitor（物理删除回收 / catalog 历史裁剪 / 增量同步 TTL）。
    pub index_janitor: bool,
    pub bot_runtime: bool,
    pub scheduler: bool,
    pub http_server: bool,
}

impl NodeStartPlan {
    /// 本节点实际承担的采集侧角色名（写进 `collector_nodes.capabilities`，供后台节点列表展示）。
    /// 只列真正会启动 job 的角色，不再写死成 4 个。
    pub fn collector_capabilities(&self) -> Vec<String> {
        let mut caps: Vec<String> = Vec::new();
        if self.crawl_workers {
            caps.push("crawler".to_string());
        }
        if self.curator_loop {
            caps.push("curator".to_string());
        }
        if self.index_janitor {
            caps.push("indexer".to_string());
        }
        if self.scheduler {
            caps.push("scheduler".to_string());
        }
        caps
    }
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
        assert!(!search_only.crawl_workers && !search_only.scheduler && !search_only.bot_runtime);
        assert!(!search_only.curator_loop && !search_only.index_janitor);

        let crawl = NodeRoleSet::from_csv("crawler").start_plan();
        assert!(crawl.crawl_workers);
        assert!(!crawl.http_server && !crawl.bot_runtime && !crawl.scheduler);
        assert!(!crawl.curator_loop && !crawl.index_janitor);

        // C-5：curator / indexer 是独立启动单元，不再顺带起采集 worker。
        let curator = NodeRoleSet::from_csv("curator").start_plan();
        assert!(curator.curator_loop);
        assert!(!curator.crawl_workers && !curator.index_janitor);
        let indexer = NodeRoleSet::from_csv("indexer").start_plan();
        assert!(indexer.index_janitor);
        assert!(!indexer.crawl_workers && !indexer.curator_loop);

        // 当前 Bot 运行时同时包含 ingress 与 notifier。
        assert!(NodeRoleSet::from_csv("notifier").start_plan().bot_runtime);
        assert!(NodeRoleSet::from_csv("ingress,scheduler").start_plan().scheduler);
    }

    #[test]
    fn collector_capabilities_list_only_roles_that_actually_start_jobs() {
        let all = NodeRoleSet::all().start_plan();
        assert_eq!(
            all.collector_capabilities(),
            vec!["crawler", "curator", "indexer", "scheduler"]
        );
        // 只有 searcher 的节点不报任何采集能力（以前会谎报 4 个）。
        assert!(NodeRoleSet::from_csv("searcher").start_plan().collector_capabilities().is_empty());
        // 混合角色只报自己那几个。
        assert_eq!(
            NodeRoleSet::from_csv("crawler,indexer").start_plan().collector_capabilities(),
            vec!["crawler", "indexer"]
        );
        assert_eq!(
            NodeRoleSet::from_csv("curator").start_plan().collector_capabilities(),
            vec!["curator"]
        );
    }
}
