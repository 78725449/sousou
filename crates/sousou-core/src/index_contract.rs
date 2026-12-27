//! 索引契约：lexical 索引名/映射版本/分词器、可见性策略与安全门禁口径。

use crate::models::{BotProfileMode, DocKind, IndexedDocument, SearchRequest, TgPeer};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// 词法索引名（本地 adapter 与未来 catalog/多节点共用的稳定身份）。
pub const LEXICAL_INDEX_NAME: &str = "sousou_lexical";
/// 当前词法索引 DocMapping 版本；schema 变化必须递增并触发派生索引重建。
pub const LEXICAL_MAPPING_VERSION: u32 = 5;
/// 中文/番号搜索分词器名。
pub const LEXICAL_TOKENIZER: &str = "sousou_jieba";

/// 默认分析器 profile（保持既有中文 Jieba 行为与 mapping 版本不变）。
pub const ANALYZER_PROFILE_JIEBA_V1: &str = "jieba_v1";
/// 可选实验 profile（纯 Rust NFKD/去变音符/Unicode 词切分 + CJK bigram/unigram）。
pub const ANALYZER_PROFILE_MULTILINGUAL_V1: &str = "multilingual_v1";
/// 实验 profile 的独立 DocMapping 版本；默认 profile 仍为 `LEXICAL_MAPPING_VERSION`。
pub const LEXICAL_MAPPING_VERSION_MULTILINGUAL_V1: u32 = 6;

/// 可版本化分析器 profile 描述符：与 DocMapping 版本/分词器名绑定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalyzerProfileSpec {
    pub id: String,
    pub version: u32,
    pub mapping_version: u32,
    pub tokenizer: String,
    pub experimental: bool,
}

impl AnalyzerProfileSpec {
    pub fn jieba_v1() -> Self {
        Self {
            id: ANALYZER_PROFILE_JIEBA_V1.to_string(),
            version: 1,
            mapping_version: LEXICAL_MAPPING_VERSION,
            tokenizer: LEXICAL_TOKENIZER.to_string(),
            experimental: false,
        }
    }

    pub fn multilingual_v1() -> Self {
        Self {
            id: ANALYZER_PROFILE_MULTILINGUAL_V1.to_string(),
            version: 1,
            mapping_version: LEXICAL_MAPPING_VERSION_MULTILINGUAL_V1,
            tokenizer: "sousou_multilingual_v1".to_string(),
            experimental: true,
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "" | ANALYZER_PROFILE_JIEBA_V1 | "sousou_jieba" => Some(Self::jieba_v1()),
            ANALYZER_PROFILE_MULTILINGUAL_V1 | "sousou_multilingual_v1" => {
                Some(Self::multilingual_v1())
            }
            _ => None,
        }
    }

    /// 非默认 profile 使用独立派生目录后缀，避免与默认 Jieba 索引混写/互相污染。
    pub fn effective_index_dir(&self, base: &str) -> String {
        let trimmed = base.trim_end_matches(['/', '\\']);
        if !self.experimental {
            trimmed.to_string()
        } else {
            format!("{trimmed}.analyzer-{}", self.id)
        }
    }
}

/// 解析 `SOUSOU_ANALYZER_PROFILE`：非法值回退默认 `jieba_v1`，返回值第二项标记发生了回退。
pub fn resolve_analyzer_profile(raw: Option<&str>) -> (AnalyzerProfileSpec, bool) {
    match raw {
        Some(value) => match AnalyzerProfileSpec::from_id(value) {
            Some(spec) => (spec, false),
            None => (AnalyzerProfileSpec::jieba_v1(), true),
        },
        None => (AnalyzerProfileSpec::jieba_v1(), false),
    }
}

/// 当前进程生效的分析器 profile（环境变量未设置时为默认 `jieba_v1`）。
pub fn active_analyzer_profile() -> AnalyzerProfileSpec {
    let raw = std::env::var("SOUSOU_ANALYZER_PROFILE").ok();
    resolve_analyzer_profile(raw.as_deref()).0
}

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
    /// 分析器 profile 标识（与 version/tokenizer 绑定；默认 jieba_v1）。
    #[serde(default)]
    pub analyzer_profile: String,
    pub fields: Vec<DocFieldCapability>,
}

impl DocMapping {
    /// 在 v1 文本字段与 v2 `is_indexed` 的基础上，补齐 B06 的 fast field：
    /// `doc_kind` / `posted_at` / `category` / `tier` / `language` / `media_kind` /
    /// `has_media` / `risk_bits` / `risk_tags` / `source_peer_id`，供过滤、分面与剪枝。
    pub fn lexical() -> Self {
        Self::for_analyzer(&AnalyzerProfileSpec::jieba_v1())
    }

    /// 按 AnalyzerProfile 生成同一套字段能力，仅切换 mapping 版本 / tokenizer / profile 标识。
    pub fn for_analyzer(profile: &AnalyzerProfileSpec) -> Self {
        let field = |name: &str, ty: &str, stored: bool, indexed: bool, fast: bool| DocFieldCapability {
            name: name.to_string(),
            field_type: ty.to_string(),
            stored,
            indexed,
            fast,
        };
        Self {
            version: profile.mapping_version,
            tokenizer: profile.tokenizer.clone(),
            analyzer_profile: profile.id.clone(),
            fields: vec![
                field("doc_id", "string", true, true, false),
                field("doc_kind", "string", false, true, true),
                field("is_indexed", "string", false, true, true),
                field("posted_at", "u64", false, true, true),
                field("category", "string", false, true, true),
                field("tier", "string", false, true, true),
                field("language", "string", false, true, true),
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

/// Lightweight document language detector used for index-time fast-field projection.
pub fn detect_document_language(text: &str) -> &'static str {
    let mut cjk = 0usize;
    let mut cyrillic = 0usize;
    let mut latin = 0usize;
    for ch in text.chars() {
        if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
            cjk += 1;
        } else if ('\u{0400}'..='\u{04ff}').contains(&ch) {
            cyrillic += 1;
        } else if ch.is_ascii_alphabetic() {
            latin += 1;
        }
    }
    let best = cjk.max(cyrillic).max(latin);
    if best == 0 {
        "unknown"
    } else if cjk == best {
        "zh"
    } else if cyrillic == best {
        "ru"
    } else {
        "en"
    }
}

/// Enabled Taxonomy keys that require a fast-field or facet projection.
pub fn indexed_taxonomy_keys() -> Vec<&'static str> {
    crate::annotation::taxonomy()
        .iter()
        .filter(|k| {
            k.enabled
                && matches!(
                    k.index_policy,
                    crate::annotation::AnnotationIndexPolicy::FastField
                        | crate::annotation::AnnotationIndexPolicy::Facet
                )
        })
        .map(|k| k.key)
        .collect()
}

/// 不可变索引分片（IndexCatalog 的条目）。第一节点本地 adapter 用单目录/世代记录表示，
/// 后续可替换为对象存储/远程 split（uri 可指向存储位置，不改变调用方契约）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// B12：物理 shard 名（如 shard-0）；空 = 兼容旧的单目录 split。
    #[serde(default)]
    pub shard_id: Option<String>,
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

/// B11：本地/远端共用的 catalog 历史默认保留数量。
pub const DEFAULT_CATALOG_HISTORY_LIMIT: usize = 20;

/// B11：索引留存策略（由 janitor 周期执行）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionPolicy {
    /// 每个节点最多保留的历史（已 retired）split 数量；active split 不计入。
    pub max_catalog_history: usize,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            max_catalog_history: DEFAULT_CATALOG_HISTORY_LIMIT,
        }
    }
}

/// B11：一次索引 janitor 执行报告（物理删除回收 + catalog 历史裁剪）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexJanitorReport {
    pub purged_deletes: usize,
    pub pruned_history: usize,
    pub remaining_pending_deletes: usize,
    pub remaining_history: usize,
    pub executed_at: Option<DateTime<Utc>>,
}
/// 索引目录：记录当前 active split 与历史 split（用于重建、回滚、删除宽限期与多节点路由）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexCatalog {
    pub index_name: String,
    pub doc_mapping_version: u32,
    pub active_split: Option<IndexSplit>,
    /// B12：一个节点可发布多个物理 shard split；旧单 split catalog 保持 active_split 兼容。
    #[serde(default)]
    pub active_splits: Vec<IndexSplit>,
    pub history: Vec<IndexSplit>,
    pub updated_at: DateTime<Utc>,
    /// 已隐藏但仍在宽限期内的文档（持久化在 catalog.json，重启后继续生效）。
    #[serde(default)]
    pub pending_deletes: Vec<PendingIndexDelete>,
}

/// 本地 catalog 持久化健康度（B01）：失败次数与最近错误；下一次变更自动重试写。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPersistStats {
    pub failures: u64,
    pub last_error: Option<String>,
}

/// 查询前按 SplitMetadata 剪枝的条件（P0-1/P0-2）。
/// 语义是「无法证明不匹配就不剪」：缺失元数据的旧 split 保留，避免漏召回。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitPruneFilter {
    /// 与 split.time_range 求交集；split 未记录时间范围时不剪。
    #[serde(default)]
    pub time_from: Option<u64>,
    #[serde(default)]
    pub time_to: Option<u64>,
    /// 必须全部包含的标签（doc_kind 等）；split.tags 为空（旧数据）时不剪。
    #[serde(default)]
    pub required_tags: Vec<String>,
    #[serde(default)]
    pub source_id: Option<i64>,
    #[serde(default)]
    pub node_id: Option<String>,
    #[serde(default)]
    pub doc_mapping_version: Option<u32>,
}

impl SplitPruneFilter {
    /// 从既有 SearchRequest 推导剪枝条件（不新增用户筛选字段）。
    pub fn from_search_request(req: &SearchRequest) -> Self {
        let mut required_tags = Vec::new();
        if let Some(kind) = req.category_filter.or_else(|| req.kind_filter()) {
            required_tags.push(kind.as_str().to_string());
        } else if let Some(branch) = req.branch_filter.as_deref() {
            match branch.trim().to_ascii_lowercase().as_str() {
                "channel" => required_tags.push(DocKind::Channel.as_str().to_string()),
                "group" => required_tags.push(DocKind::Group.as_str().to_string()),
                "bot" => required_tags.push(DocKind::Bot.as_str().to_string()),
                "video" => required_tags.push(DocKind::Video.as_str().to_string()),
                "sticker" => required_tags.push(DocKind::Sticker.as_str().to_string()),
                // content 覆盖多种 doc_kind，不按单一 tag 剪枝。
                _ => {}
            }
        }
        Self {
            time_from: None,
            time_to: None,
            required_tags,
            source_id: None,
            node_id: None,
            doc_mapping_version: Some(active_analyzer_profile().mapping_version),
        }
    }
}

impl IndexSplit {
    /// leaf 路由键：同一 split_id 在不同节点也可能重复，路由必须同时带 node_id。
    pub fn leaf_id(&self) -> String {
        match self.node_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(node) => format!("{node}/{}", self.split_id),
            None => self.split_id.clone(),
        }
    }

    /// split 是否可能满足剪枝条件。仅 published split 可被检索。
    pub fn matches_prune(&self, filter: &SplitPruneFilter) -> bool {
        if !self.state.eq_ignore_ascii_case("published") {
            return false;
        }
        if let Some(version) = filter.doc_mapping_version {
            if self.doc_mapping_version != version {
                return false;
            }
        }
        if let Some((from, to)) = self.time_range {
            if let Some(q_from) = filter.time_from {
                if to < q_from {
                    return false;
                }
            }
            if let Some(q_to) = filter.time_to {
                if from > q_to {
                    return false;
                }
            }
        }
        if !filter.required_tags.is_empty() && !self.tags.is_empty() {
            let present: Vec<String> = self.tags.iter().map(|t| t.to_ascii_lowercase()).collect();
            if !filter
                .required_tags
                .iter()
                .all(|t| present.iter().any(|p| p == &t.to_ascii_lowercase()))
            {
                return false;
            }
        }
        if let (Some(want), Some(have)) = (filter.source_id, self.source_id) {
            if want != have {
                return false;
            }
        }
        if let (Some(want), Some(have)) = (filter.node_id.as_deref(), self.node_id.as_deref()) {
            if !want.eq_ignore_ascii_case(have) {
                return false;
            }
        }
        true
    }
}

/// 从候选 splits 中选出可能命中的 published splits，并返回剪掉的数量。
pub fn select_splits(splits: &[IndexSplit], filter: &SplitPruneFilter) -> (Vec<IndexSplit>, usize) {
    let total = splits.len();
    let kept: Vec<IndexSplit> = splits
        .iter()
        .filter(|s| s.matches_prune(filter))
        .cloned()
        .collect();
    let pruned = total.saturating_sub(kept.len());
    (kept, pruned)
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
    /// 按共享 catalog 剪枝后命中的 splits（空 = 走旧的本地 leaf 计划，不做 catalog 路由）。
    #[serde(default)]
    pub candidate_splits: Vec<IndexSplit>,
    /// 被元数据剪枝掉的 split 数量（可观测）。
    #[serde(default)]
    pub pruned_splits: usize,
}

impl SearchPlan {
    /// 从共享 catalog splits + 剪枝条件生成查询计划：
    /// 每 leaf 预算 = ceil(总召回预算 / 命中 split 数)；全部被剪掉时预算仍保留但无候选 leaf。
    pub fn from_catalog(
        index_name: &str,
        splits: &[IndexSplit],
        filter: &SplitPruneFilter,
        total_limit: usize,
        local_snapshot_generation: u64,
    ) -> Self {
        let (matched, pruned) = select_splits(splits, filter);
        let n = matched.len();
        let total_limit = total_limit.max(1);
        let per_leaf_limit = if n == 0 {
            total_limit
        } else {
            total_limit.div_ceil(n).max(1)
        };
        let snapshot_generation = matched
            .iter()
            .map(|s| s.generation)
            .max()
            .unwrap_or(local_snapshot_generation);
        let candidate_leaves = matched.iter().map(|s| s.leaf_id()).collect();
        SearchPlan {
            plan_id: format!(
                "{}:g{}:s{}:p{}",
                index_name, snapshot_generation, n, pruned
            ),
            index_name: index_name.to_string(),
            snapshot_generation,
            candidate_leaves,
            per_leaf_limit,
            created_at: Utc::now(),
            candidate_splits: matched,
            pruned_splits: pruned,
        }
    }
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
/// P0-5 unified visibility policy: Allow / Hide / Downrank / Label / AgeGate + reason codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisibilityAction { Allow, Hide, Downrank, Label, AgeGate }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibilityDecision { pub action: VisibilityAction, pub reason_codes: Vec<String> }

#[derive(Debug, Clone, Copy)]
pub struct VisibilityFlags {
    pub hidden: bool,
    pub blacklisted: bool,
    pub subject_indexed: bool,
    pub adult: bool,
    pub impersonation_risk: bool,
    pub minor_age_signal: bool,
    pub minor_filter: bool,
    pub safety_gate: bool,
    pub bot_profile: BotProfileMode,
}

impl Default for VisibilityFlags {
    fn default() -> Self {
        Self {
            hidden: false,
            blacklisted: false,
            subject_indexed: true,
            adult: false,
            impersonation_risk: false,
            minor_age_signal: false,
            minor_filter: false,
            safety_gate: false,
            bot_profile: BotProfileMode::FullAccess,
        }
    }
}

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
    /// Pure decision matrix shared by search, discovery and detail surfaces.
    pub fn evaluate_flags(surface: &str, flags: &VisibilityFlags) -> VisibilityDecision {
        let _ = surface;
        let mut reasons: Vec<String> = Vec::new();
        let mut hide = false;
        if flags.hidden { hide = true; reasons.push("hidden_doc".to_string()); }
        if flags.blacklisted { hide = true; reasons.push("blacklisted".to_string()); }
        if !flags.subject_indexed { hide = true; reasons.push("peer_not_indexed".to_string()); }
        if flags.safety_gate { hide = true; reasons.push("safety_gate".to_string()); }
        if flags.bot_profile == BotProfileMode::SafeIos && flags.adult {
            hide = true;
            reasons.push("safe_ios_adult".to_string());
        }
        if flags.minor_age_signal {
            if flags.minor_filter {
                hide = true;
                reasons.push("minor_age".to_string());
            } else if !hide {
                reasons.push("minor_age_review".to_string());
                return VisibilityDecision { action: VisibilityAction::AgeGate, reason_codes: reasons };
            }
        }
        if hide {
            return VisibilityDecision { action: VisibilityAction::Hide, reason_codes: reasons };
        }
        if flags.impersonation_risk {
            reasons.push("impersonation_risk".to_string());
            return VisibilityDecision { action: VisibilityAction::Downrank, reason_codes: reasons };
        }
        if flags.adult {
            reasons.push("adult_content".to_string());
            return VisibilityDecision { action: VisibilityAction::Label, reason_codes: reasons };
        }
        VisibilityDecision { action: VisibilityAction::Allow, reason_codes: Vec::new() }
    }

    pub fn evaluate(input: &VisibilityInput<'_>) -> VisibilityDecision {
        let gate = input.doc.gate_reason.trim().to_ascii_lowercase();
        let safety_gate = gate.starts_with("safety_redline") || gate.starts_with("csam");
        let adult = input.doc.is_nsfw || input.peer.is_some_and(|p| p.is_nsfw);
        let flags = VisibilityFlags {
            hidden: input.hidden_doc,
            blacklisted: input.blacklisted,
            subject_indexed: input.peer.map(|p| p.is_indexed()).unwrap_or(true),
            adult,
            impersonation_risk: input.peer.is_some_and(|p| p.impersonation_risk),
            minor_age_signal: input.minor_age_signal,
            minor_filter: input.minor_filter,
            safety_gate,
            bot_profile: input.bot_profile,
        };
        Self::evaluate_flags(input.surface, &flags)
    }

    pub fn evaluate_peer(
        surface: &str,
        peer: &TgPeer,
        hidden: bool,
        blacklisted: bool,
        bot_profile: BotProfileMode,
    ) -> VisibilityDecision {
        let flags = VisibilityFlags {
            hidden,
            blacklisted,
            subject_indexed: peer.is_indexed(),
            adult: peer.is_nsfw,
            impersonation_risk: peer.impersonation_risk,
            bot_profile,
            ..Default::default()
        };
        Self::evaluate_flags(surface, &flags)
    }
}

#[cfg(test)]
mod split_tests {
    use super::*;
    use crate::models::{DocKind, SearchRequest};

    fn split(
        id: &str,
        node: &str,
        generation: u64,
        state: &str,
        tags: &[&str],
        time_range: Option<(u64, u64)>,
        version: u32,
    ) -> IndexSplit {
        IndexSplit {
            split_id: id.into(),
            index_name: LEXICAL_INDEX_NAME.into(),
            doc_mapping_version: version,
            uri: format!("ram://{node}/{id}"),
            state: state.into(),
            generation,
            doc_count: 1,
            created_at: Utc::now(),
            time_range,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            maturity: "published".into(),
            source_id: None,
            node_id: Some(node.into()),
            shard_id: None,
            delete_opstamp: Some(generation),
            num_merge_ops: 0,
            doc_mapping_uid: format!("sousou_lexical:v{version}"),
        }
    }

    #[test]
    fn split_pruning_is_conservative_and_plan_budgets_per_leaf() {
        let splits = vec![
            split("a", "node-0", 1, "published", &["post"], Some((10, 40)), 4),
            split("b", "node-1", 3, "published", &["post"], Some((30, 50)), 4),
            split("c", "node-2", 2, "published", &["channel"], Some((30, 50)), 4),
            split("d", "node-3", 9, "retired", &["post"], Some((30, 50)), 4),
            split("e", "node-4", 4, "published", &["post"], Some((30, 50)), 3),
        ];
        let filter = SplitPruneFilter {
            time_from: Some(25),
            time_to: Some(35),
            required_tags: vec!["post".into()],
            source_id: None,
            node_id: None,
            doc_mapping_version: Some(4),
        };
        let (kept, pruned) = select_splits(&splits, &filter);
        assert_eq!(kept.len(), 2);
        assert_eq!(pruned, 3);
        assert!(kept.iter().all(|s| s.state == "published"));

        let plan = SearchPlan::from_catalog(LEXICAL_INDEX_NAME, &splits, &filter, 11, 7);
        assert_eq!(plan.candidate_splits.len(), 2);
        assert_eq!(plan.pruned_splits, 3);
        assert_eq!(plan.per_leaf_limit, 6, "ceil(11 / 2)");
        assert_eq!(plan.snapshot_generation, 3);
        assert_eq!(
            plan.candidate_leaves,
            vec!["node-0/a".to_string(), "node-1/b".to_string()]
        );

        // 缺元数据的老 split 保守保留。
        let legacy = split("legacy", "node-9", 1, "published", &[], None, 4);
        assert!(legacy.matches_prune(&filter));

        // 全部被剪时没有候选 leaf，预算保持总预算。
        let none = SearchPlan::from_catalog(
            LEXICAL_INDEX_NAME,
            &splits,
            &SplitPruneFilter {
                required_tags: vec!["audio".into()],
                doc_mapping_version: Some(4),
                ..Default::default()
            },
            10,
            7,
        );
        assert!(none.candidate_splits.is_empty());
        assert!(none.candidate_leaves.is_empty());
        assert_eq!(none.pruned_splits, 5);
        assert_eq!(none.per_leaf_limit, 10);
        assert_eq!(none.snapshot_generation, 7);
    }

    #[test]
    fn split_prune_filter_uses_existing_request_fields_only() {
        let mut req = SearchRequest::default();
        req.category_filter = Some(DocKind::Video);
        let f = SplitPruneFilter::from_search_request(&req);
        assert_eq!(f.required_tags, vec!["video".to_string()]);
        assert_eq!(f.doc_mapping_version, Some(LEXICAL_MAPPING_VERSION));

        req.category_filter = None;
        req.facets.insert("kind".into(), "audio".into());
        assert_eq!(
            SplitPruneFilter::from_search_request(&req).required_tags,
            vec!["audio".to_string()]
        );

        req.facets.clear();
        req.branch_filter = Some("group".into());
        assert_eq!(
            SplitPruneFilter::from_search_request(&req).required_tags,
            vec!["group".to_string()]
        );

        req.branch_filter = Some("bot".into());
        assert_eq!(
            SplitPruneFilter::from_search_request(&req).required_tags,
            vec!["bot".to_string()]
        );

        req.branch_filter = Some("content".into());
        assert!(SplitPruneFilter::from_search_request(&req)
            .required_tags
            .is_empty());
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
            views: 0, forwards: 0, replies: 0, reactions: 0, impressions: 0, clicks: 0, simhash: 0, status: "indexed".into(),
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

        let full_adult = VisibilityInput { bot_profile: BotProfileMode::FullAccess, ..safe };
        let decision = VisibilityPolicy::evaluate(&full_adult);
        assert_eq!(decision.action, VisibilityAction::Label);
        assert!(decision.reason_codes.contains(&"adult_content".to_string()));

        let age_gate = VisibilityPolicy::evaluate_flags(
            "search",
            &VisibilityFlags { minor_age_signal: true, ..Default::default() },
        );
        assert_eq!(age_gate.action, VisibilityAction::AgeGate);
        assert!(age_gate.reason_codes.contains(&"minor_age_review".to_string()));

        let minor_filter = VisibilityPolicy::evaluate_flags(
            "search",
            &VisibilityFlags { minor_age_signal: true, minor_filter: true, ..Default::default() },
        );
        assert_eq!(minor_filter.action, VisibilityAction::Hide);
        assert!(minor_filter.reason_codes.contains(&"minor_age".to_string()));

        let downrank = VisibilityPolicy::evaluate_flags(
            "search",
            &VisibilityFlags { impersonation_risk: true, adult: true, ..Default::default() },
        );
        assert_eq!(downrank.action, VisibilityAction::Downrank);
        assert!(downrank.reason_codes.contains(&"impersonation_risk".to_string()));
    }
    #[test]
    fn doc_mapping_uses_taxonomy_fast_field_registry() {
        let mapping = DocMapping::lexical();
        for name in ["category", "tier", "language"] {
            let field = mapping.field(name).expect("mapped fast field");
            assert!(field.fast, "{name} must be fast");
        }
        let keys = indexed_taxonomy_keys();
        for key in [
            "doc_kind",
            "category",
            "tier",
            "language",
            "published_at",
            "source_peer_id",
        ] {
            assert!(keys.contains(&key), "taxonomy key {key} must be indexed");
        }
        assert_eq!(detect_document_language("\u{4e2d}\u{6587}\u{6d4b}\u{8bd5}"), "zh");
        assert_eq!(detect_document_language("hello world"), "en");
        assert_eq!(detect_document_language("Привет мир"), "ru");
        assert_eq!(detect_document_language("中文测试你好 hello"), "zh");
    }

    #[test]
    fn analyzer_profiles_bind_mapping_version_and_fallback() {
        let (default, fallback) = resolve_analyzer_profile(None);
        assert!(!fallback);
        assert_eq!(default.id, ANALYZER_PROFILE_JIEBA_V1);
        assert_eq!(default.mapping_version, LEXICAL_MAPPING_VERSION);
        assert_eq!(default.tokenizer, LEXICAL_TOKENIZER);
        assert_eq!(default.effective_index_dir("/data/idx"), "/data/idx");

        let (multi, fallback) = resolve_analyzer_profile(Some("multilingual_v1"));
        assert!(!fallback);
        assert_eq!(multi.id, ANALYZER_PROFILE_MULTILINGUAL_V1);
        assert_eq!(multi.mapping_version, LEXICAL_MAPPING_VERSION_MULTILINGUAL_V1);
        assert!(multi.experimental);
        assert_eq!(multi.effective_index_dir("/data/idx"), "/data/idx.analyzer-multilingual_v1");
        let mapping = DocMapping::for_analyzer(&multi);
        assert_eq!(mapping.version, LEXICAL_MAPPING_VERSION_MULTILINGUAL_V1);
        assert_eq!(mapping.tokenizer, multi.tokenizer);
        assert_eq!(mapping.analyzer_profile, ANALYZER_PROFILE_MULTILINGUAL_V1);

        let (unknown, fallback) = resolve_analyzer_profile(Some("unknown_profile"));
        assert!(fallback, "unknown profile must fall back to default");
        assert_eq!(unknown.id, ANALYZER_PROFILE_JIEBA_V1);
        let legacy = DocMapping::lexical();
        assert_eq!(legacy.version, LEXICAL_MAPPING_VERSION);
        assert_eq!(legacy.analyzer_profile, ANALYZER_PROFILE_JIEBA_V1);
    }
}
