//! 五张编排表的行类型与存储端口（docs/command-subject-contract.md §5、§13.1）。
//!
//! 表：`copy_override` / `nav_button` / `entry` / `revision` / `session`。
//! 命令清单、流程骨架、默认文案**不在**这里（代码真源）。

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Result;

/// `copy_override` 行：哪句话被改成了什么（只覆盖代码里定义的东西）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyOverride {
    pub menu_id: i64,
    /// `command` | `step` | `button`
    #[serde(rename = "target_kind")]
    pub target_kind: String,
    /// 命令名 / step id / button id
    pub target_id: String,
    /// `description` | `entry_hint` | `title` | `prompt` | `placeholder` | `hint` | `label`
    pub field: String,
    pub value: String,
}

/// `nav_button` 行：编排新建的按钮（主页 / 启动欢迎 / 命令步骤共用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavButton {
    #[serde(default)]
    pub id: i64,
    pub menu_id: i64,
    /// `home` | `start_welcome` | `command_step`
    pub owner_kind: String,
    #[serde(default)]
    pub owner_id: String,
    /// `command` | `url`
    pub binding_kind: String,
    pub binding_ref: String,
    pub label: String,
    #[serde(default)]
    pub sort: i32,
}

/// `entry` 行：编排授予的额外入口（斜杠不进表）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowEntry {
    pub menu_id: i64,
    /// `command_menu` | `chat_menu_button` | `deep_link` | `start_flow`
    pub kind: String,
    pub ref_id: String,
    #[serde(default = "default_true")]
    pub published: bool,
    #[serde(default)]
    pub sort: i32,
}

fn default_true() -> bool {
    true
}

/// `revision` 行：发布快照（覆盖 / 导航按钮 / 入口三张表的当前值）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowRevision {
    pub id: i64,
    pub menu_id: i64,
    pub payload: Value,
    pub published_at: DateTime<Utc>,
    #[serde(default)]
    pub published_by: Option<i64>,
}

/// `session` 行：一次交互 = 一条 session（run）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowSession {
    #[serde(default)]
    pub id: i64,
    pub menu_id: i64,
    pub revision_id: i64,
    pub user_id: i64,
    pub chat_id: i64,
    pub command: String,
    #[serde(default)]
    pub step_id: String,
    #[serde(default)]
    pub data: Value,
    /// `active` | `done` | `cancelled` | `expired`
    pub status: String,
    pub expires_at: DateTime<Utc>,
}

/// 五张表的存储端口（`sousou-storage` 的 memory 与 pg 两个实现）。
#[async_trait]
pub trait CommandFlowStore: Send + Sync {
    // --- copy_override ---
    async fn list_copy_overrides(&self, menu_id: i64) -> Result<Vec<CopyOverride>>;
    async fn upsert_copy_override(&self, row: &CopyOverride) -> Result<()>;
    async fn delete_copy_override(
        &self,
        menu_id: i64,
        target_kind: &str,
        target_id: &str,
        field: &str,
    ) -> Result<()>;

    // --- nav_button ---
    async fn list_nav_buttons(&self, menu_id: i64) -> Result<Vec<NavButton>>;
    /// `id == 0` 插入（返回新 id）；否则按 id 更新。返回最终 id。
    async fn upsert_nav_button(&self, row: &NavButton) -> Result<i64>;
    async fn delete_nav_button(&self, menu_id: i64, id: i64) -> Result<()>;

    // --- entry ---
    async fn list_entries(&self, menu_id: i64) -> Result<Vec<FlowEntry>>;
    async fn upsert_entry(&self, row: &FlowEntry) -> Result<()>;
    async fn delete_entry(&self, menu_id: i64, kind: &str, ref_id: &str) -> Result<()>;

    // --- revision ---
    async fn insert_flow_revision(
        &self,
        menu_id: i64,
        payload: &Value,
        published_by: Option<i64>,
    ) -> Result<FlowRevision>;
    async fn list_flow_revisions(&self, menu_id: i64) -> Result<Vec<FlowRevision>>;
    async fn get_flow_revision(&self, id: i64) -> Result<Option<FlowRevision>>;

    // --- session ---
    /// 开新会话：先把 `(user_id, chat_id)` 的 `active` 全部置 `cancelled`，再插入新行。
    async fn start_flow_session(&self, row: &FlowSession) -> Result<FlowSession>;
    async fn get_active_flow_session(
        &self,
        user_id: i64,
        chat_id: i64,
    ) -> Result<Option<FlowSession>>;
    async fn update_flow_session(&self, row: &FlowSession) -> Result<()>;
    async fn cancel_active_flow_sessions(&self, user_id: i64, chat_id: i64) -> Result<()>;
}
