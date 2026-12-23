use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Storage row for one system bot's menu (draft + published pointer).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotMenu {
    pub bot_username: String,
    #[serde(default)]
    pub draft_doc: Value,
    #[serde(default)]
    pub published_revision_id: Option<i64>,
    #[serde(default)]
    pub published_revision_no: Option<i32>,
    #[serde(default)]
    pub published_doc: Option<Value>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub updated_by: Option<i64>,
    pub updated_at: DateTime<Utc>,
}

/// Immutable-ish published menu version; rollback appends a new revision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotMenuRevision {
    pub id: i64,
    pub bot_username: String,
    pub version_no: i32,
    pub doc: Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub published_by: Option<i64>,
    #[serde(default)]
    pub note: String,
}
