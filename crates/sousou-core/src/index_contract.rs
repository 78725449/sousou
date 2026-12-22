use crate::models::IndexedDocument;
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

/// 索引目录：记录当前 active split 与历史 split（用于重建、回滚与多节点路由）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexCatalog {
    pub index_name: String,
    pub doc_mapping_version: u32,
    pub active_split: Option<IndexSplit>,
    pub history: Vec<IndexSplit>,
    pub updated_at: DateTime<Utc>,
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
