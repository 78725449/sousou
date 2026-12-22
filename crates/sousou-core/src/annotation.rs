//! 统一标注层（Annotation Layer）v1 契约（P0-0）。
//!
//! 规则（见 `docs/annotation-contract.md` 与 `docs/architecture-target.md` 2.2）：
//! - `Annotation` 是带 value / confidence / source / version / evidence 的资产记录；
//! - `Taxonomy` 是注册表（键、facet、值类型、允许来源、索引策略、是否硬红线、是否可人工改）；
//! - `Annotator` 是内容标注器接口（按内容类型/规则族实现，纯函数可批量）；
//! - Badge 由标注投影，不在这里定义。

use crate::models::IndexedDocument;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// 标注主体类型：内容（doc_id）或主体（peer_id）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubjectType {
    Content,
    Peer,
}

impl SubjectType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Peer => "peer",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value.trim() {
            "content" => Some(Self::Content),
            "peer" => Some(Self::Peer),
            _ => None,
        }
    }
}

/// 标注来源。冲突时按 `priority()` 取高者；安全红线由 `hard_redline` 独立前置，不受此表影响。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationSource {
    Rule,
    Model,
    Human,
    Import,
}

impl AnnotationSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Model => "model",
            Self::Human => "human",
            Self::Import => "import",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value.trim() {
            "rule" => Some(Self::Rule),
            "model" => Some(Self::Model),
            "human" => Some(Self::Human),
            "import" => Some(Self::Import),
            _ => None,
        }
    }

    /// 人工 > 规则 > 模型 > 导入。
    pub fn priority(self) -> u8 {
        match self {
            Self::Import => 0,
            Self::Model => 1,
            Self::Rule => 2,
            Self::Human => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationStatus {
    #[default]
    Active,
    Superseded,
    Retired,
}

impl AnnotationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Superseded => "superseded",
            Self::Retired => "retired",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value.trim() {
            "active" => Some(Self::Active),
            "superseded" => Some(Self::Superseded),
            "retired" => Some(Self::Retired),
            _ => None,
        }
    }
}

/// 标注值：布尔 / 数值 / 文本 / 多值标签。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AnnotationValue {
    Bool(bool),
    Number(f64),
    Text(String),
    Tags(Vec<String>),
}

impl AnnotationValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(v) => Some(v.as_str()),
            _ => None,
        }
    }

    pub fn as_tags(&self) -> Option<&[String]> {
        match self {
            Self::Tags(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    /// 该值是否代表“命中/为真”（用于徽章投影与策略）。
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Bool(v) => *v,
            Self::Number(v) => *v != 0.0,
            Self::Text(v) => !v.trim().is_empty(),
            Self::Tags(v) => !v.is_empty(),
        }
    }
}

impl From<bool> for AnnotationValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<f64> for AnnotationValue {
    fn from(v: f64) -> Self {
        Self::Number(v)
    }
}

impl From<String> for AnnotationValue {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}

impl From<&str> for AnnotationValue {
    fn from(v: &str) -> Self {
        Self::Text(v.to_string())
    }
}

impl From<Vec<String>> for AnnotationValue {
    fn from(v: Vec<String>) -> Self {
        Self::Tags(v)
    }
}

fn default_confidence() -> f64 {
    1.0
}

/// 一条标注记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    #[serde(default)]
    pub id: i64,
    pub subject_type: SubjectType,
    pub subject_id: String,
    pub key: String,
    pub value: AnnotationValue,
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    pub source: AnnotationSource,
    #[serde(default)]
    pub source_version: String,
    #[serde(default)]
    pub evidence: Value,
    #[serde(default)]
    pub status: AnnotationStatus,
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

impl Annotation {
    pub fn new(
        subject_type: SubjectType,
        subject_id: impl Into<String>,
        key: &str,
        value: impl Into<AnnotationValue>,
        source: AnnotationSource,
    ) -> Self {
        Self {
            id: 0,
            subject_type,
            subject_id: subject_id.into(),
            key: key.to_string(),
            value: value.into(),
            confidence: 1.0,
            source,
            source_version: String::new(),
            evidence: json!({}),
            status: AnnotationStatus::Active,
            created_at: None,
            updated_at: None,
            expires_at: None,
        }
    }

    pub fn content(doc_id: &str, key: &str, value: impl Into<AnnotationValue>) -> Self {
        Self::new(SubjectType::Content, doc_id, key, value, AnnotationSource::Rule)
    }

    pub fn peer(peer_id: i64, key: &str, value: impl Into<AnnotationValue>) -> Self {
        Self::new(SubjectType::Peer, peer_id.to_string(), key, value, AnnotationSource::Rule)
    }

    pub fn with_confidence(mut self, confidence: f64) -> Self {
        self.confidence = confidence.clamp(0.0, 1.0);
        self
    }

    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.source_version = version.into();
        self
    }

    pub fn with_evidence(mut self, evidence: Value) -> Self {
        self.evidence = evidence;
        self
    }

    pub fn is_active(&self) -> bool {
        self.status == AnnotationStatus::Active
    }

    pub fn is_redline(&self) -> bool {
        taxonomy_key(&self.key).is_some_and(|k| k.hard_redline)
    }
}

/// 标注 facet 分层（框架要宽、第一批 key 要精）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationFacet {
    Fact,
    Semantic,
    Quality,
    Safety,
    Relation,
    Behavior,
    Editorial,
}

impl AnnotationFacet {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fact => "fact",
            Self::Semantic => "semantic",
            Self::Quality => "quality",
            Self::Safety => "safety",
            Self::Relation => "relation",
            Self::Behavior => "behavior",
            Self::Editorial => "editorial",
        }
    }
}

/// 标注在检索面的落点策略（决定是否允许进索引与如何进）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationIndexPolicy {
    None,
    FastField,
    Facet,
    Tag,
}

impl AnnotationIndexPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::FastField => "fast_field",
            Self::Facet => "facet",
            Self::Tag => "tag",
        }
    }
}

/// 标签字典条目（注册表而非写死枚举）。
#[derive(Debug, Clone)]
pub struct TaxonomyKey {
    pub key: &'static str,
    pub facet: AnnotationFacet,
    /// bool | number | text | tags | enum | multi_enum
    pub value_kind: &'static str,
    pub allowed_sources: &'static [AnnotationSource],
    pub index_policy: AnnotationIndexPolicy,
    /// 可进入索引/tag 字段的基数上限（None = 不限）。
    pub cardinality_cap: Option<usize>,
    pub human_editable: bool,
    /// 硬红线：SafetySentinel 前置，任何下游策略不可覆盖。
    pub hard_redline: bool,
    /// 主体聚合方式：none | any | count | topk
    pub aggregation: &'static str,
    pub ttl_days: Option<i64>,
    /// 第一批是否启用（false = 已登记待启用）。
    pub enabled: bool,
    pub description: &'static str,
}

const SRC_RULE: &[AnnotationSource] = &[AnnotationSource::Rule];
const SRC_RULE_MODEL: &[AnnotationSource] = &[AnnotationSource::Rule, AnnotationSource::Model];
const SRC_RULE_HUMAN: &[AnnotationSource] = &[AnnotationSource::Rule, AnnotationSource::Human];
const SRC_RULE_MODEL_HUMAN: &[AnnotationSource] = &[
    AnnotationSource::Rule,
    AnnotationSource::Model,
    AnnotationSource::Human,
    AnnotationSource::Import,
];
const SRC_SAFETY: &[AnnotationSource] = &[
    AnnotationSource::Rule,
    AnnotationSource::Model,
    AnnotationSource::Human,
];

fn build_taxonomy() -> Vec<TaxonomyKey> {
    use AnnotationFacet::*;
    use AnnotationIndexPolicy as Idx;
    macro_rules! key {
        ($key:expr, $facet:expr, $kind:expr, $sources:expr, $idx:expr, $cap:expr, $human:expr, $redline:expr, $agg:expr, $ttl:expr, $enabled:expr, $desc:expr) => {
            TaxonomyKey {
                key: $key,
                facet: $facet,
                value_kind: $kind,
                allowed_sources: $sources,
                index_policy: $idx,
                cardinality_cap: $cap,
                human_editable: $human,
                hard_redline: $redline,
                aggregation: $agg,
                ttl_days: $ttl,
                enabled: $enabled,
                description: $desc,
            }
        };
    }
    vec![
        // ---- 事实层 ----
        key!("doc_kind", Fact, "text", SRC_RULE, Idx::FastField, None, false, false, "count", None, true, "内容类型（与 DocMapping 既有字段一致）"),
        key!("media_kind", Fact, "text", SRC_RULE, Idx::FastField, None, false, false, "count", None, true, "媒体类型：video/photo/audio/file/sticker/none"),
        key!("published_at", Fact, "number", SRC_RULE, Idx::FastField, None, false, false, "none", None, true, "发布时间 unix 秒"),
        key!("has_media", Fact, "bool", SRC_RULE, Idx::FastField, None, false, false, "any", None, true, "是否带媒体"),
        key!("media_codes", Fact, "tags", SRC_RULE_HUMAN, Idx::None, Some(8), true, false, "topk", None, true, "番号/资源码（高基数，不入索引）"),
        key!("source_peer_id", Fact, "number", SRC_RULE, Idx::FastField, None, false, false, "none", None, true, "来源主体 ID"),
        key!("category", Fact, "text", SRC_RULE, Idx::FastField, None, false, false, "count", None, true, "Document branch: channel/group/bot/content"),
        key!("tier", Editorial, "text", SRC_RULE_MODEL_HUMAN, Idx::FastField, None, true, false, "count", None, true, "Content tier D/E/F/G/none"),
        // ---- 安全风险 ----
        key!("adult", Safety, "bool", SRC_RULE_MODEL_HUMAN, Idx::FastField, None, true, false, "any", None, true, "成人/NSFW"),
        key!("gambling", Safety, "bool", SRC_SAFETY, Idx::FastField, None, true, false, "any", None, true, "网赌"),
        key!("fraud", Safety, "bool", SRC_SAFETY, Idx::FastField, None, true, false, "any", None, true, "诈骗/洗钱"),
        key!("keyword_stuffing", Safety, "bool", SRC_SAFETY, Idx::FastField, None, true, false, "any", None, true, "关键词堆砌"),
        key!("low_quality", Safety, "bool", SRC_RULE_MODEL_HUMAN, Idx::None, None, true, false, "any", None, true, "低质/噪声"),
        key!("ad", Safety, "bool", SRC_SAFETY, Idx::FastField, None, true, false, "any", None, true, "违规广告/引流"),
        key!("illegal", Safety, "bool", SRC_SAFETY, Idx::FastField, None, true, false, "any", None, true, "违法（非红线类）"),
        key!("safety_redline", Safety, "bool", SRC_RULE, Idx::FastField, None, false, true, "any", None, true, "安全红线（硬前置）"),
        key!("csam_suspect", Safety, "bool", &[AnnotationSource::Rule, AnnotationSource::Model], Idx::FastField, None, false, true, "any", None, true, "涉未成年嫌疑（硬红线）"),
        key!("impersonation", Safety, "bool", SRC_RULE_MODEL_HUMAN, Idx::None, None, true, false, "any", None, true, "高仿（主体）"),
        // ---- 质量 ----
        key!("lure", Quality, "bool", SRC_RULE_HUMAN, Idx::None, None, true, false, "any", None, true, "诱饵短片（视频）"),
        key!("short_preview", Quality, "bool", SRC_RULE, Idx::None, None, false, false, "any", None, true, "短视频预览（视频）"),
                key!("invalid", Quality, "bool", SRC_RULE, Idx::None, None, false, false, "any", None, true, "无效主体（质量分为 Invalid）"),
                key!("off_language", Quality, "bool", SRC_RULE_HUMAN, Idx::None, None, true, false, "any", None, true, "非中文主体（审核原因）"),
                key!("too_small", Quality, "bool", SRC_RULE_HUMAN, Idx::None, None, true, false, "any", None, true, "规模太小（审核原因）"),
                key!("spam_directory", Safety, "bool", SRC_RULE_HUMAN, Idx::None, None, true, false, "any", None, true, "导航刷量（审核原因）"),
                key!("pure_ad", Safety, "bool", SRC_RULE_HUMAN, Idx::None, None, true, false, "any", None, true, "纯广告号（审核原因）"),
                key!("needs_human", Editorial, "bool", SRC_RULE_HUMAN, Idx::None, None, true, false, "any", None, true, "需人工判断（审核原因）"),
        // ---- 关系 ----
        key!("duplicate", Relation, "bool", SRC_RULE_HUMAN, Idx::None, None, true, false, "any", None, true, "跨频道重复（simhash 簇）"),
        key!("content_cluster_id", Relation, "text", SRC_RULE, Idx::None, None, false, false, "topk", None, true, "内容指纹（十六进制，高基数）"),
        // ---- 已登记待启用（planned） ----
        key!("topic_l1", Semantic, "text", SRC_RULE_MODEL_HUMAN, Idx::FastField, Some(64), true, false, "topk", None, false, "一级主题分类（待主题标注器）"),
        key!("topic_l2", Semantic, "tags", SRC_RULE_MODEL_HUMAN, Idx::Facet, Some(64), true, false, "topk", None, false, "二级主题标签（待主题标注器）"),
        key!("entities", Semantic, "tags", SRC_RULE_MODEL, Idx::None, None, true, false, "topk", None, false, "实体列表（高基数）"),
        key!("language", Fact, "text", SRC_RULE_MODEL_HUMAN, Idx::FastField, Some(64), true, false, "count", None, true, "语言（规则检测标记，支持 zh/ru/en/unknown）"),
        key!("quality_tier", Quality, "text", SRC_RULE_MODEL_HUMAN, Idx::None, None, true, false, "count", None, false, "内容质量等级（待质量标注器）"),
        key!("violence", Safety, "bool", SRC_RULE_MODEL_HUMAN, Idx::FastField, None, true, false, "any", None, false, "暴力（待标注器）"),
        key!("spam", Safety, "bool", SRC_RULE_MODEL_HUMAN, Idx::FastField, None, true, false, "any", None, false, "垃圾/自动化（待标注器）"),
        key!("ad_solicitation", Safety, "bool", SRC_RULE_MODEL_HUMAN, Idx::FastField, None, true, false, "any", None, false, "拉群/引流广告（待标注器）"),
        key!("editorial_category", Editorial, "text", &[AnnotationSource::Human, AnnotationSource::Rule], Idx::None, None, true, false, "topk", None, false, "人工分类（抽屉迁移后启用）"),
        key!("rating_tier", Editorial, "text", &[AnnotationSource::Human, AnnotationSource::Rule, AnnotationSource::Model], Idx::None, None, true, false, "count", None, false, "评级 D/E/F/G（主体，待抽屉迁移）"),
        key!("review_reason", Editorial, "text", &[AnnotationSource::Human, AnnotationSource::Rule], Idx::None, None, true, false, "topk", None, false, "驳回/审核原因（待迁移）"),
    ]
}

/// Taxonomy v1 注册表（进程内唯一）。
pub fn taxonomy_v1() -> &'static [TaxonomyKey] {
    static TAXONOMY: OnceLock<Vec<TaxonomyKey>> = OnceLock::new();
    TAXONOMY.get_or_init(build_taxonomy).as_slice()
}

pub fn taxonomy_key(key: &str) -> Option<&'static TaxonomyKey> {
    taxonomy_v1().iter().find(|k| k.key == key)
}

pub fn is_hard_redline(key: &str) -> bool {
    taxonomy_key(key).is_some_and(|k| k.hard_redline)
}

/// 内容标注上下文（`duplicate` 由调用方按跨频道 simhash 簇判定后传入）。
pub struct AnnotationContext<'a> {
    pub doc: &'a IndexedDocument,
    pub duplicate: bool,
}

/// 内容标注器接口：纯函数、可批量、自报版本与输出键。
pub trait Annotator: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> &'static str {
        "rules-v1"
    }
    fn keys(&self) -> &'static [&'static str];
    fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation>;
}

/// 索引投影用风险位（DocMapping `risk_bits` u64 位图），只收 bool 类安全/质量 key。
pub const RISK_BIT_ADULT: u64 = 1 << 0;
pub const RISK_BIT_GAMBLING: u64 = 1 << 1;
pub const RISK_BIT_FRAUD: u64 = 1 << 2;
pub const RISK_BIT_KEYWORD_STUFFING: u64 = 1 << 3;
pub const RISK_BIT_LOW_QUALITY: u64 = 1 << 4;
pub const RISK_BIT_AD: u64 = 1 << 5;
pub const RISK_BIT_ILLEGAL: u64 = 1 << 6;
pub const RISK_BIT_SAFETY_REDLINE: u64 = 1 << 7;
pub const RISK_BIT_CSAM_SUSPECT: u64 = 1 << 8;

pub fn annotation_risk_bit(key: &str) -> u64 {
    match key {
        "adult" => RISK_BIT_ADULT,
        "gambling" => RISK_BIT_GAMBLING,
        "fraud" => RISK_BIT_FRAUD,
        "keyword_stuffing" => RISK_BIT_KEYWORD_STUFFING,
        "low_quality" => RISK_BIT_LOW_QUALITY,
        "ad" => RISK_BIT_AD,
        "illegal" => RISK_BIT_ILLEGAL,
        "safety_redline" => RISK_BIT_SAFETY_REDLINE,
        "csam_suspect" => RISK_BIT_CSAM_SUSPECT,
        _ => 0,
    }
}

/// 从标注集合归并 `risk_bits`（只收 active 且为真的标注）。
pub fn risk_bits_from_annotations(annotations: &[Annotation]) -> u64 {
    annotations
        .iter()
        .filter(|a| a.is_active() && a.value.is_truthy())
        .fold(0u64, |acc, a| acc | annotation_risk_bit(&a.key))
}

/// 风险标签（供 Tantivy `risk_tags` fast field 做查询前过滤）。
pub fn risk_tags_from_annotations(annotations: &[Annotation]) -> Vec<String> {
    let mut tags: BTreeSet<String> = BTreeSet::new();
    for ann in annotations {
        if ann.is_active() && ann.value.is_truthy() && annotation_risk_bit(&ann.key) != 0 {
            tags.insert(ann.key.clone());
        }
    }
    tags.into_iter().collect()
}

/// 索引投影（标注 -> 索引 fast field）：由同一份 Annotation 结果计算一次。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentProjection {
    pub risk_bits: u64,
    pub risk_tags: Vec<String>,
}

impl DocumentProjection {
    pub fn from_annotations(annotations: &[Annotation]) -> Self {
        Self {
            risk_bits: risk_bits_from_annotations(annotations),
            risk_tags: risk_tags_from_annotations(annotations),
        }
    }
}

/// 同 key 竞争中，候选来源是否严格高于现有来源。
pub fn outranks(candidate: AnnotationSource, existing: AnnotationSource) -> bool {
    candidate.priority() > existing.priority()
}

/// 主体画像快照：由内容 / 主体标注聚合出的计数与风险位（P0-0 `SubjectProfiler` 契约）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectProfile {
    pub peer_id: i64,
    /// 每个标注 key 的命中次数（仅统计 active 且 truthy 的值）。
    pub counts: BTreeMap<String, usize>,
    pub risk_bits: u64,
}

/// 主体聚合器：把内容标注按 key 汇总成主体画像（不改变评分公式）。
pub struct SubjectProfiler;

impl SubjectProfiler {
    pub fn summarize(peer_id: i64, annotations: &[Annotation]) -> SubjectProfile {
        let mut counts = BTreeMap::new();
        for ann in annotations {
            if !ann.is_active() || !ann.value.is_truthy() {
                continue;
            }
            *counts.entry(ann.key.clone()).or_insert(0) += 1;
        }
        let risk_bits = risk_bits_from_annotations(annotations);
        SubjectProfile {
            peer_id,
            counts,
            risk_bits,
        }
    }
}

/// 同 key 写入守卫：候选标注是否允许替换现有 active 标注。
///
/// 规则：
/// - 一般 key：来源优先级 人工 > 规则 > 模型 > 导入；同级允许更新（例如规则升版、人工再次修改），低优先级不得覆盖高优先级；
/// - 硬红线 key：只允许 Taxonomy 声明的 allowed_sources 写入，人工不得覆盖；低优先级不得把已有的真值改成假。
pub fn can_supersede(candidate: &Annotation, existing: &Annotation) -> bool {
    if existing.key != candidate.key {
        return false;
    }
    if existing.is_redline() {
        let Some(spec) = taxonomy_key(&candidate.key) else {
            return false;
        };
        if !spec.allowed_sources.contains(&candidate.source) {
            return false;
        }
        if candidate.source.priority() < existing.source.priority() {
            return false;
        }
        if existing.value.is_truthy()
            && !candidate.value.is_truthy()
            && candidate.source.priority() == existing.source.priority()
        {
            return false;
        }
        return true;
    }
    candidate.source.priority() >= existing.source.priority()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taxonomy_v1_has_unique_keys_and_valid_policies() {
        let keys = taxonomy_v1();
        assert!(keys.len() >= 20, "taxonomy v1 should cover the first batch");
        let mut seen = std::collections::HashSet::new();
        for k in keys {
            assert!(seen.insert(k.key), "duplicate taxonomy key {}", k.key);
            assert!(!k.allowed_sources.is_empty(), "{} needs allowed sources", k.key);
            assert!(!k.description.is_empty(), "{} needs a description", k.key);
            if !k.human_editable {
                assert!(
                    !k.allowed_sources.contains(&AnnotationSource::Human) || k.hard_redline,
                    "{} is not human-editable",
                    k.key
                );
            }
        }
        let bits = risk_bits_from_annotations(&[
            Annotation::content("d", "adult", true),
            Annotation::content("d", "gambling", false),
            Annotation::content("d", "csam_suspect", true),
        ]);
        assert_eq!(bits, RISK_BIT_ADULT | RISK_BIT_CSAM_SUSPECT);
        assert!(taxonomy_key("safety_redline").unwrap().hard_redline);
        assert!(taxonomy_key("csam_suspect").unwrap().hard_redline);
        assert!(!taxonomy_key("gambling").unwrap().hard_redline);
        assert!(taxonomy_key("nope").is_none());
    }

    #[test]
    fn annotation_value_roundtrip_and_truthiness() {
        for v in [
            AnnotationValue::Bool(true),
            AnnotationValue::Number(3.5),
            AnnotationValue::Text("zh".into()),
            AnnotationValue::Tags(vec!["a".into(), "b".into()]),
        ] {
            let json = serde_json::to_value(&v).unwrap();
            let back: AnnotationValue = serde_json::from_value(json).unwrap();
            assert_eq!(v, back);
        }
        assert!(AnnotationValue::Bool(true).is_truthy());
        assert!(!AnnotationValue::Bool(false).is_truthy());
        assert!(!AnnotationValue::Tags(vec![]).is_truthy());
        assert!(AnnotationValue::Text("x".into()).is_truthy());
    }

    #[test]
    fn source_priority_is_human_over_rule_over_model_over_import() {
        assert!(outranks(AnnotationSource::Human, AnnotationSource::Rule));
        assert!(outranks(AnnotationSource::Rule, AnnotationSource::Model));
        assert!(outranks(AnnotationSource::Model, AnnotationSource::Import));
        assert!(!outranks(AnnotationSource::Rule, AnnotationSource::Human));
        assert!(!outranks(AnnotationSource::Rule, AnnotationSource::Rule));
    }

    #[test]
    fn subject_profiler_aggregates_truthy_active_annotations() {
        let mut a = Annotation::content("d1", "gambling", true);
        a.status = AnnotationStatus::Active;
        let mut b = Annotation::content("d2", "gambling", true);
        b.status = AnnotationStatus::Active;
        let mut c = Annotation::content("d3", "adult", false);
        c.status = AnnotationStatus::Active;
        let profile = SubjectProfiler::summarize(-1001, &[a, b, c]);
        assert_eq!(profile.peer_id, -1001);
        assert_eq!(profile.counts.get("gambling"), Some(&2));
        assert!(profile.counts.get("adult").is_none());
        assert_eq!(profile.risk_bits, RISK_BIT_GAMBLING);
        let proj = DocumentProjection::from_annotations(&[Annotation::content("d1", "gambling", true), Annotation::content("d1", "adult", true)]);
        assert_eq!(proj.risk_tags, vec!["adult".to_string(), "gambling".to_string()]);
    }

    #[test]
    fn priority_guard_blocks_lower_sources_and_protects_redlines() {
        let human = Annotation::new(SubjectType::Content, "d1", "adult", false, AnnotationSource::Human);
        let rule = Annotation::new(SubjectType::Content, "d1", "adult", true, AnnotationSource::Rule);
        let model = Annotation::new(SubjectType::Content, "d1", "adult", true, AnnotationSource::Model);
        assert!(!can_supersede(&rule, &human));
        assert!(!can_supersede(&model, &human));
        assert!(can_supersede(&human, &rule));
        assert!(can_supersede(&rule, &model));
        assert!(can_supersede(&rule, &rule));
        let red_human = Annotation::new(SubjectType::Content, "d1", "safety_redline", false, AnnotationSource::Human);
        let red_rule = Annotation::new(SubjectType::Content, "d1", "safety_redline", true, AnnotationSource::Rule);
        assert!(!can_supersede(&red_human, &red_rule));
        let red_model = Annotation::new(SubjectType::Content, "d1", "csam_suspect", false, AnnotationSource::Model);
        let red_rule2 = Annotation::new(SubjectType::Content, "d1", "csam_suspect", true, AnnotationSource::Rule);
        assert!(!can_supersede(&red_model, &red_rule2));
    }

    #[test]
    fn annotation_constructors_default_to_active_rule_with_full_confidence() {
        let a = Annotation::content("d1", "adult", true).with_evidence(json!({"rule":"is_nsfw"}));
        assert_eq!(a.subject_type, SubjectType::Content);
        assert_eq!(a.source, AnnotationSource::Rule);
        assert_eq!(a.status, AnnotationStatus::Active);
        assert!((a.confidence - 1.0).abs() < f64::EPSILON);
        assert!(a.is_active());
        assert_eq!(a.evidence["rule"], "is_nsfw");
        let p = Annotation::peer(-1001, "impersonation", true);
        assert_eq!(p.subject_id, "-1001");
        assert_eq!(p.subject_type, SubjectType::Peer);
    }
}