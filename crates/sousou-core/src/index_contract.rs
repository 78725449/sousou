use crate::models::{BotProfileMode, IndexedDocument, TgPeer};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// 词法索引名（本地 adapter 与未来 catalog/多节点共用的稳定身份）。
pub const LEXICAL_INDEX_NAME: &str = "sousou_lexical";
/// 当前词法索引 DocMapping 版本；schema 变化必须递增并触发派生索引重建。
pub const LEXICAL_MAPPING_VERSION: u32 = 4;
/// 中文/番号搜索分词器名。
pub const LEXICAL_TOKENIZER: &str = "sousou_jieba";

/// 展示/搜索可见性：唯一两态，与 `status` 字段同口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Indexed,
    Hidden,
}

impl Visibility {
    pub fn from_status(status: &str) -> Self {
        if status.eq_ignore_ascii_case("hidden") {
            Self::Hidden
        } else {
            Self::Indexed
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Indexed => "indexed",
            Self::Hidden => "hidden",
        }
    }

    pub fn is_visible(self) -> bool {
        matches!(self, Self::Indexed)
    }
}

/// 索引策略：数据面（DB 行）始终保留；这里只决定是否写入检索派生面。
/// 与 `Visibility`（展示/搜索可见性）、`Risk`（gate_reason / marks）分属不同维度，不混用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexPolicy {
    pub lexical: bool,
    pub vector: bool,
    pub fast_fields: bool,
}

impl IndexPolicy {
    /// 单条内容是否进入检索面只看自身可见性（索引开关）与向量能力；
    /// 主体总开关不在这里覆盖单条（由搜索前的主体可见性过滤 + 主体开关的检索面联动处理）。
    pub fn for_document(doc: &IndexedDocument) -> Self {
        let visible = Visibility::from_status(&doc.status).is_visible();
        Self {
            lexical: visible,
            vector: visible && doc.has_vector,
            fast_fields: visible,
        }
    }
}

/// 一个字段在索引映射中的能力声明（stored / indexed / fast）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocFieldCapability {
    pub name: String,
    /// text | string | u64
    pub field_type: String,
    pub stored: bool,
    pub indexed: bool,
    pub fast: bool,
}

/// 索引文档映射：字段能力、tokenizer、版本。schema 变更必须递增版本并重建派生索引。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocMapping {
    pub version: u32,
    pub tokenizer: String,
    pub fields: Vec<DocFieldCapability>,
}

impl DocMapping {
    /// v2：在 v1（doc_id/doc_kind/title/peer_title/body/media_codes/payload_json）上新增
    /// `is_indexed` 字符串 fast field，用于查询前可见性过滤（hidden 不占 TopK 名额）。
    pub fn lexical_v4() -> Self {
        let field = |name: &str, ty: &str, stored: bool, indexed: bool, fast: bool| DocFieldCapability {
            name: name.to_string(),
            field_type: ty.to_string(),
            stored,
            indexed,
            fast,
        };
        Self {
            version: LEXICAL_MAPPING_VERSION,
            tokenizer: LEXICAL_TOKENIZER.to_string(),
            fields: vec![
                field("doc_id", "string", true, true, false),
                field("doc_kind", "string", false, true, true),
field("is_indexed", "string", false, true, true),
                field("posted_at", "u64", false, true, true),
                field("media_kind", "string", false, true, true),
                field("has_media", "string", false, true, true),
                field("risk_bits", "u64", false, true, true),
                field("risk_tags", "string", false, true, true),
                field("source_peer_id", "i64", false, true, true),
                field("title", "text", false, true, false),
                field("peer_title", "text", false, true, false),
                field("body", "text", false, true, false),
                field("media_codes", "string", false, true, false),
                field("payload_json", "string", true, false, false),
            ],
        }
    }

    pub fn field(&self, name: &str) -> Option<&DocFieldCapability> {
        self.fields.iter().find(|f| f.name == name)
    }
}

/// 不可变索引分片（IndexCatalog 的条目）。第一节点本地 adapter 用单目录/世代记录表示，
/// 后续可替换为对象存储/远程 split（uri 可指向存储位置，不改变调用方契约）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexSplit {
    pub split_id: String,
    pub index_name: String,
    pub doc_mapping_version: u32,
    pub uri: String,
    /// building | published | retired
    pub state: String,
    pub generation: u64,
    pub doc_count: u64,
    pub created_at: DateTime<Utc>,
    // --- P0-1 SplitMetadata：剪枝 / 合并 / 多节点路由所需元数据（serde default 兼容旧 catalog） ---
    #[serde(default)]
    pub time_range: Option<(u64, u64)>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub maturity: String,
    #[serde(default)]
    pub source_id: Option<i64>,
    #[serde(default)]
    pub node_id: Option<String>,
    #[serde(default)]
    pub delete_opstamp: Option<u64>,
    #[serde(default)]
    pub num_merge_ops: u32,
    #[serde(default)]
    pub doc_mapping_uid: String,
}

/// 删除宽限期内的待物理清理文档。隐藏立即生效（索引文档改写为 is_indexed=0），
/// 物理删除直到 `purge_after` 之后才执行，确保宽限期严格大于搜索游标 TTL。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingIndexDelete {
    pub doc_id: String,
    pub hidden_at: DateTime<Utc>,
    pub purge_after: DateTime<Utc>,
}

/// 索引目录：记录当前 active split 与历史 split（用于重建、回滚、删除宽限期与多节点路由）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexCatalog {
    pub index_name: String,
    pub doc_mapping_version: u32,
    pub active_split: Option<IndexSplit>,
    pub history: Vec<IndexSplit>,
    pub updated_at: DateTime<Utc>,
    /// 已隐藏但仍在宽限期内的文档（持久化在 catalog.json，重启后继续生效）。
    #[serde(default)]
    pub pending_deletes: Vec<PendingIndexDelete>,
}

/// 查询计划（P0-2）：协调器按 catalog / 快照生成的本次查询叶子与预算。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchPlan {
    pub plan_id: String,
    pub index_name: String,
    /// 查询钉住的索引快照世代（0 = 未知/非索引源）。
    pub snapshot_generation: u64,
    pub candidate_leaves: Vec<String>,
    pub per_leaf_limit: usize,
    pub created_at: DateTime<Utc>,
}

/// 查询使用的不可变索引快照（对应 Tantivy Searcher 视图）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexSnapshot {
    pub index_name: String,
    pub doc_mapping_version: u32,
    pub generation: u64,
    pub doc_count: u64,
}

/// 一次词法索引提交回执：携带 generation 与提交时刻，供发布日志、checkpoint 原子提交与 time-to-search 使用。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishReceipt {
    pub index_name: String,
    pub generation: u64,
    pub doc_count: u64,
    pub batch_docs: usize,
    pub committed_at: DateTime<Utc>,
    pub node_id: String,
}
/// P0-5 可见性策略引擎：统一输出 Allow / Hide / Downrank / Label / AgeGate + 原因码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisibilityAction { Allow, Hide, Downrank, Label, AgeGate }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibilityDecision { pub action: VisibilityAction, pub reason_codes: Vec<String> }

pub struct VisibilityInput<'a> {
    pub surface: &'a str,
    pub doc: &'a IndexedDocument,
    pub peer: Option<&'a TgPeer>,
    pub hidden_doc: bool,
    pub blacklisted: bool,
    pub bot_profile: BotProfileMode,
    pub minor_filter: bool,
    pub minor_age_signal: bool,
}

pub struct VisibilityPolicy;
impl VisibilityPolicy {
    pub fn evaluate(input: &VisibilityInput<'_>) -> VisibilityDecision {
        let mut reasons: Vec<String> = Vec::new();
        if input.hidden_doc { reasons.push("hidden_doc".to_string()); }
        if input.blacklisted { reasons.push("blacklisted".to_string()); }
        if let Some(peer) = input.peer { if !peer.is_indexed() { reasons.push("peer_not_indexed".to_string()); } }
        let adult = input.doc.is_nsfw || input.peer.is_some_and(|p| p.is_nsfw);
        if input.bot_profile == BotProfileMode::SafeIos && adult { reasons.push("safe_ios_adult".to_string()); }
        if input.minor_filter && input.minor_age_signal { reasons.push("minor_age".to_string()); }
        if reasons.is_empty() {
            VisibilityDecision { action: VisibilityAction::Allow, reason_codes: Vec::new() }
        } else {
            VisibilityDecision { action: VisibilityAction::Hide, reason_codes: reasons }
        }
    }
}

#[cfg(test)]
mod visibility_tests {
    use super::*;
    use crate::models::DocKind;
    use chrono::Utc;

    fn doc(nsfw: bool) -> IndexedDocument {
        IndexedDocument {
            doc_id: "doc:1".into(), doc_kind: DocKind::Post, peer_id: -1, peer_username: None, peer_title: "p".into(),
            message_id: None, url: "https://t.me/p/1".into(), title: "t".into(), body: "b".into(), media_codes: vec![],
            media_meta: Default::default(), media_fingerprint: 0, is_nsfw: nsfw, has_vector: false, tier: String::new(),
            views: 0, forwards: 0, replies: 0, impressions: 0, clicks: 0, simhash: 0, status: "indexed".into(),
            gate_reason: String::new(), published_at: Utc::now(), indexed_at: Utc::now(),
        }
    }

    #[test]
    fn visibility_policy_returns_reasons() {
        let d = doc(false);
        let base = VisibilityInput { surface: "search", doc: &d, peer: None, hidden_doc: false, blacklisted: false, bot_profile: BotProfileMode::FullAccess, minor_filter: false, minor_age_signal: false };
        assert_eq!(VisibilityPolicy::evaluate(&base).action, VisibilityAction::Allow);
        let hidden = VisibilityInput { hidden_doc: true, ..base };
        let decision = VisibilityPolicy::evaluate(&hidden);
        assert_eq!(decision.action, VisibilityAction::Hide);
        assert!(decision.reason_codes.contains(&"hidden_doc".to_string()));
        let adult = doc(true);
        let safe = VisibilityInput { surface: "search", doc: &adult, peer: None, hidden_doc: false, blacklisted: false, bot_profile: BotProfileMode::SafeIos, minor_filter: false, minor_age_signal: false };
        let decision = VisibilityPolicy::evaluate(&safe);
        assert_eq!(decision.action, VisibilityAction::Hide);
        assert!(decision.reason_codes.contains(&"safe_ios_adult".to_string()));
    }
}
