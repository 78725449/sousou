use crate::catalog::LocalIndexCatalog;
use async_trait::async_trait;
use parking_lot::Mutex;
use sousou_algo::{normalize_cjk, GLOBAL_JIEBA};
use sousou_core::*;
use std::collections::BTreeSet;
use std::path::Path;
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, Occur, Query, QueryParser, TermQuery};
use tantivy::schema::{
    Field, IndexRecordOption, NumericOptions, Schema, TextFieldIndexing, TextOptions, Value, FAST, STORED, STRING,
};
use tantivy::tokenizer::{Token, TokenStream, Tokenizer};
use tantivy::{doc, Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

const TOKENIZER_NAME: &str = LEXICAL_TOKENIZER;

/// Custom Tantivy Tokenizer combining Traditional->Simplified normalization,
/// Jieba search-mode segmentation, and alphanumeric code preservation.
#[derive(Clone)]
pub struct SousouJiebaTokenizer;

pub struct VecTokenStream {
    tokens: Vec<Token>,
    index: usize,
}

impl TokenStream for VecTokenStream {
    fn advance(&mut self) -> bool {
        if self.index < self.tokens.len() {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn token(&self) -> &Token {
        &self.tokens[self.index - 1]
    }

    fn token_mut(&mut self) -> &mut Token {
        &mut self.tokens[self.index - 1]
    }
}

impl Tokenizer for SousouJiebaTokenizer {
    type TokenStream<'a> = VecTokenStream;

    fn token_stream<'a>(&'a mut self, text: &'a str) -> Self::TokenStream<'a> {
        let normalized = normalize_cjk(text);
        let words = GLOBAL_JIEBA.cut_for_search(&normalized, true);
        let mut tokens = Vec::with_capacity(words.len());
        let mut pos = 0usize;

        for w in words {
            let trimmed = w.word.trim();
            if trimmed.is_empty()
                || trimmed
                    .chars()
                    .all(|c| c.is_whitespace() || c.is_ascii_punctuation())
            {
                continue;
            }
            tokens.push(Token {
                offset_from: 0,
                offset_to: trimmed.len(),
                position: pos,
                text: trimmed.to_string(),
                position_length: 1,
            });
            pos += 1;
        }

        VecTokenStream { tokens, index: 0 }
    }
}

/// Twitter `Earlybird` equivalent: real-time inverted index powered by Tantivy + custom Chinese/Code tokenizer.
pub struct TantivyLexicalIndex {
    index: Index,
    reader: IndexReader,
    writer: Mutex<IndexWriter>,
    catalog: LocalIndexCatalog,
    f_doc_id: Field,
    f_doc_kind: Field,
    f_is_indexed: Field,
    f_posted_at: Field,
    f_media_kind: Field,
    f_has_media: Field,
    f_risk_bits: Field,
    f_risk_tags: Field,
    f_source_peer_id: Field,
    f_title: Field,
    f_peer_title: Field,
    f_body: Field,
    f_media_codes: Field,
    f_payload_json: Field,
}

impl TantivyLexicalIndex {
    pub fn open_or_in_ram(dir_path: Option<&str>) -> Result<Self> {
        let mut schema_builder = Schema::builder();

        let text_indexing = TextFieldIndexing::default()
            .set_tokenizer(TOKENIZER_NAME)
            .set_index_option(IndexRecordOption::WithFreqsAndPositions);
        let text_opts = TextOptions::default().set_indexing_options(text_indexing);

        let f_doc_id = schema_builder.add_text_field("doc_id", STRING | STORED);
        let f_doc_kind = schema_builder.add_text_field("doc_kind", STRING | FAST);
        let f_is_indexed = schema_builder.add_text_field("is_indexed", STRING | FAST);
        let numeric_fast = NumericOptions::default().set_indexed().set_fast();
        let f_posted_at = schema_builder.add_u64_field("posted_at", numeric_fast.clone());
        let f_media_kind = schema_builder.add_text_field("media_kind", STRING | FAST);
        let f_has_media = schema_builder.add_text_field("has_media", STRING | FAST);
        let f_risk_bits = schema_builder.add_u64_field("risk_bits", numeric_fast.clone());
        let f_risk_tags = schema_builder.add_text_field("risk_tags", STRING | FAST);
        let f_source_peer_id = schema_builder.add_i64_field("source_peer_id", numeric_fast);
        let f_title = schema_builder.add_text_field("title", text_opts.clone());
        let f_peer_title = schema_builder.add_text_field("peer_title", text_opts.clone());
        let f_body = schema_builder.add_text_field("body", text_opts);
        let f_media_codes = schema_builder.add_text_field("media_codes", STRING);
        let f_payload_json = schema_builder.add_text_field("payload_json", STORED);

        let schema = schema_builder.build();

        let index = if let Some(path_str) = dir_path {
            let p = Path::new(path_str);
            std::fs::create_dir_all(p)
                .map_err(|e| SousouError::Index(format!("mkdir tantivy dir failed: {e}")))?;
            let mmap_dir = tantivy::directory::MmapDirectory::open(p)
                .map_err(|e| SousouError::Index(format!("open tantivy mmap dir failed: {e}")))?;
            Index::open_or_create(mmap_dir, schema)
                .map_err(|e| SousouError::Index(format!("open tantivy index failed: {e}")))?
        } else {
            Index::create_in_ram(schema)
        };

        index
            .tokenizers()
            .register(TOKENIZER_NAME, SousouJiebaTokenizer);

        let writer = index
            .writer(50_000_000)
            .map_err(|e| SousouError::Index(format!("create tantivy writer failed: {e}")))?;

        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(|e| SousouError::Index(format!("create tantivy reader failed: {e}")))?;

        let catalog = LocalIndexCatalog::open(LEXICAL_INDEX_NAME, LEXICAL_MAPPING_VERSION, dir_path);

        Ok(Self {
            index,
            reader,
            writer: Mutex::new(writer),
            catalog,
            f_doc_id,
            f_doc_kind,
            f_is_indexed,
            f_posted_at,
            f_media_kind,
            f_has_media,
            f_risk_bits,
            f_risk_tags,
            f_source_peer_id,
            f_title,
            f_peer_title,
            f_body,
            f_media_codes,
            f_payload_json,
        })
    }

    /// 单文档写入：内部委托批量实现，一次 commit（供重建 / 测试等直接调用方）。
    pub fn upsert_document(&self, doc: &IndexedDocument) -> Result<()> {
        self.upsert_documents(std::slice::from_ref(doc))
    }

    /// 已算好投影的单文档写入（入库主链使用：规则只算一次，投影随文档一起落索引）。
    pub fn upsert_document_projected(
        &self,
        doc: &IndexedDocument,
        projection: &sousou_core::DocumentProjection,
    ) -> Result<()> {
        self.upsert_documents_projected(&[(doc, projection)])
    }

    /// 批量写入（规则标注已由调用方统一计算，risk_bits / risk_tags 直接投影）：一次 commit + reader reload。
    /// Tantivy 面向批量提交；逐条 commit 会制造大量小段并拖慢全量采集。
    pub fn upsert_documents_projected(
        &self,
        docs: &[(&IndexedDocument, &sousou_core::DocumentProjection)],
    ) -> Result<()> {
        if docs.is_empty() {
            return Ok(());
        }
        let mut writer = self.writer.lock();
        let mut min_ts = u64::MAX;
        let mut max_ts = 0u64;
        let mut tags: BTreeSet<String> = BTreeSet::new();
        for (doc, projection) in docs {
            let ts = doc.published_at.timestamp().max(0) as u64;
            min_ts = min_ts.min(ts);
            max_ts = max_ts.max(ts);
            tags.insert(doc.doc_kind.as_str().to_string());
            let payload = serde_json::to_string(doc)
                .map_err(|e| SousouError::Index(format!("serialize doc failed: {e}")))?;
            writer.delete_term(Term::from_field_text(self.f_doc_id, &doc.doc_id));
            let mut tdoc = doc!(
                self.f_doc_id => doc.doc_id.as_str(),
                self.f_doc_kind => doc.doc_kind.as_str(),
                self.f_is_indexed => if doc.is_indexed() { "1" } else { "0" },
                self.f_title => doc.title.as_str(),
                self.f_peer_title => doc.peer_title.as_str(),
                self.f_body => doc.body.as_str(),
                self.f_payload_json => payload,
            );
            let media_kind = match doc.doc_kind {
                DocKind::Video => "video",
                DocKind::Photo => "photo",
                DocKind::Audio => "audio",
                DocKind::File => "file",
                DocKind::Sticker => "sticker",
                _ => "none",
            };
            let has_media = if matches!(doc.doc_kind, DocKind::Video | DocKind::Photo | DocKind::Audio | DocKind::File | DocKind::Sticker) { "1" } else { "0" };
            tdoc.add_u64(self.f_posted_at, doc.published_at.timestamp().max(0) as u64);
            tdoc.add_text(self.f_media_kind, media_kind);
            tdoc.add_text(self.f_has_media, has_media);
            tdoc.add_u64(self.f_risk_bits, projection.risk_bits);
            for tag in &projection.risk_tags {
                tdoc.add_text(self.f_risk_tags, tag.as_str());
            }
            tdoc.add_i64(self.f_source_peer_id, doc.peer_id);
            for code in &doc.media_codes {
                tdoc.add_text(self.f_media_codes, code.to_ascii_uppercase());
            }
            writer
                .add_document(tdoc)
                .map_err(|e| SousouError::Index(format!("tantivy add_document failed: {e}")))?;
        }
        writer
            .commit()
            .map_err(|e| SousouError::Index(format!("tantivy commit failed: {e}")))?;
        // 发布锁（P0-8）：commit → reader reload → catalog 发布在同一个 writer 锁内完成，
        // 防止并发写插入到 publish 中间（本地单节点；多节点由共享 catalog / 发布锁扩展）。
        let _ = self.reader.reload();
        let time_range = if max_ts > 0 && min_ts <= max_ts {
            Some((min_ts, max_ts))
        } else {
            None
        };
        self.catalog.record_commit_with(
            self.reader.searcher().num_docs(),
            time_range,
            tags.into_iter().collect(),
        );
        drop(writer);
        Ok(())
    }

    /// 批量写入：供重建 / 测试等未单独计算标注的调用方（内部只算一次标注）。
    pub fn upsert_documents(&self, docs: &[IndexedDocument]) -> Result<()> {
        if docs.is_empty() {
            return Ok(());
        }
        let projections: Vec<sousou_core::DocumentProjection> = docs
            .iter()
            .map(|doc| {
                let annotations = sousou_algo::annotate_document(doc, false);
                sousou_core::DocumentProjection::from_annotations(&annotations)
            })
            .collect();
        let projected: Vec<(&IndexedDocument, &sousou_core::DocumentProjection)> = docs
            .iter()
            .zip(projections.iter())
            .map(|(doc, projection)| (doc, projection))
            .collect();
        self.upsert_documents_projected(&projected)
    }

    /// Removes documents from the inverted index (takedown / moderation).
    pub fn remove_documents(&self, doc_ids: &[String]) -> Result<()> {
        if doc_ids.is_empty() {
            return Ok(());
        }
        let mut writer = self.writer.lock();
        for id in doc_ids {
            writer.delete_term(Term::from_field_text(self.f_doc_id, id));
        }
        writer
            .commit()
            .map_err(|e| SousouError::Index(format!("tantivy commit failed: {e}")))?;
        drop(writer);
        let _ = self.reader.reload();
        self.catalog.record_commit(self.reader.searcher().num_docs());
        Ok(())
    }

    /// 当前索引目录快照（split 世代 / DocMapping 版本）。
    pub fn catalog_snapshot(&self) -> IndexCatalog {
        self.catalog.snapshot()
    }

    /// 当前不可变索引快照信息；每次查询用 `reader.searcher()` 固定一个一致视图。
    pub fn index_snapshot(&self) -> IndexSnapshot {
        let cat = self.catalog.snapshot();
        let searcher = self.reader.searcher();
        IndexSnapshot {
            index_name: cat.index_name,
            doc_mapping_version: cat.doc_mapping_version,
            generation: cat.active_split.as_ref().map(|s| s.generation).unwrap_or(0),
            doc_count: searcher.num_docs(),
        }
    }
}

#[async_trait]
impl CandidateSource for TantivyLexicalIndex {
    fn source_name(&self) -> &'static str {
        "tantivy_earlybird_lexical"
    }

    fn snapshot_generation(&self) -> Option<u64> {
        self.catalog
            .snapshot()
            .active_split
            .map(|s| s.generation)
    }

    async fn retrieve(
        &self,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        let searcher = self.reader.searcher();

        let mut parser =
            QueryParser::for_index(&self.index, vec![self.f_title, self.f_peer_title, self.f_body]);
        parser.set_field_boost(self.f_title, 3.0);
        parser.set_field_boost(self.f_peer_title, 1.8);
        parser.set_field_boost(self.f_body, 1.0);

        let mut full_q_str = query.normalized_text.clone();
        for syn in &query.expanded_terms {
            full_q_str.push(' ');
            full_q_str.push_str(syn);
        }

        let mut clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        if !full_q_str.trim().is_empty() {
            if let Ok(parsed_q) = parser.parse_query(&full_q_str) {
                clauses.push((Occur::Should, parsed_q));
            }
        }

        // High-boost exact media code term clauses (e.g. SSNI-888 / FC2-PPV-3192841)
        for code in &query.extracted_codes {
            let term = Term::from_field_text(self.f_media_codes, &code.to_ascii_uppercase());
            let tq = TermQuery::new(term, IndexRecordOption::Basic);
            clauses.push((
                Occur::Should,
                Box::new(tantivy::query::BoostQuery::new(Box::new(tq), 6.0)),
            ));
        }

        if clauses.is_empty() {
            return Ok(Vec::new());
        }

        let text_bool = BooleanQuery::new(clauses);
        let mut must: Vec<(Occur, Box<dyn Query>)> =
            vec![(Occur::Must, Box::new(text_bool) as Box<dyn Query>)];

        // 既有 kind 筛选：媒体子类型走 media_kind + has_media fast field；其余走 doc_kind。
        if let Some(kind) = request.kind_filter() {
            if matches!(
                kind,
                DocKind::Video | DocKind::Photo | DocKind::Audio | DocKind::File | DocKind::Sticker
            ) {
                must.push((
                    Occur::Must,
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.f_media_kind, kind.as_str()),
                        IndexRecordOption::Basic,
                    )),
                ));
                must.push((
                    Occur::Must,
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.f_has_media, "1"),
                        IndexRecordOption::Basic,
                    )),
                ));
            } else {
                must.push((
                    Occur::Must,
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.f_doc_kind, kind.as_str()),
                        IndexRecordOption::Basic,
                    )),
                ));
            }
        } else if let Some(kinds) = request.branch().and_then(DocKind::kinds_for_branch) {
            let kind_should: Vec<(Occur, Box<dyn Query>)> = kinds
                .iter()
                .map(|k| {
                    let t = Term::from_field_text(self.f_doc_kind, k.as_str());
                    (
                        Occur::Should,
                        Box::new(TermQuery::new(t, IndexRecordOption::Basic)) as Box<dyn Query>,
                    )
                })
                .collect();
            must.push((
                Occur::Must,
                Box::new(BooleanQuery::new(kind_should)) as Box<dyn Query>,
            ));
        } else if let Some(cat) = request.category_filter {
            let cat_term = Term::from_field_text(self.f_doc_kind, cat.as_str());
            must.push((
                Occur::Must,
                Box::new(TermQuery::new(cat_term, IndexRecordOption::Basic)),
            ));
        }

        // 既有 `chat:@username` 过滤：先用 source_peer_id fast field 剪枝。
        if let Some(peer_id) = query.forced_peer_id {
            must.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_i64(self.f_source_peer_id, peer_id),
                    IndexRecordOption::Basic,
                )),
            ));
        }

        // 查询前可见性过滤（fast field）：hidden 文档不占 TopK 名额，也不依赖 TopK 后过滤。
        must.push((
            Occur::Must,
            Box::new(TermQuery::new(
                Term::from_field_text(self.f_is_indexed, "1"),
                IndexRecordOption::Basic,
            )),
        ));

        // 未成年过滤：先用 active 标注投影的 risk_tags 在查询前过滤，再保留后续策略层复核。
        // （SafeIos 的 adult 过滤仍在 FilterPolicy 内计数，保持既有统计口径不变。）
        if request.minor_filter {
            for tag in ["csam_suspect", "safety_redline"] {
                must.push((
                    Occur::MustNot,
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.f_risk_tags, tag),
                        IndexRecordOption::Basic,
                    )),
                ));
            }
        }

        let root_query: Box<dyn Query> = Box::new(BooleanQuery::new(must));

        let top_docs = searcher
            .search(&root_query, &TopDocs::with_limit(limit).order_by_score())
            .map_err(|e| SousouError::Index(format!("tantivy search failed: {e}")))?;

        let mut out = Vec::with_capacity(top_docs.len());
        for (rank_idx, (score, doc_addr)) in top_docs.into_iter().enumerate() {
            if let Ok(retrieved) = searcher.doc::<TantivyDocument>(doc_addr) {
                if let Some(json_str) = retrieved
                    .get_first(self.f_payload_json)
                    .and_then(|v| v.as_str())
                {
                    if let Ok(doc) = serde_json::from_str::<IndexedDocument>(json_str) {
                        // 索引开关关闭（已隐藏）的内容不占召回名额：payload 里带着状态，直接跳过。
                        if !doc.is_indexed() {
                            continue;
                        }
                        out.push(RecalledCandidate {
                            document: doc,
                            lexical_rank: Some(rank_idx + 1),
                            lexical_score: score as f64,
                            vector_rank: None,
                            vector_score: 0.0,
                        });
                    }
                }
            }
        }
        Ok(out)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: &str, body: &str) -> IndexedDocument {
        IndexedDocument {
            doc_id: id.to_string(),
            doc_kind: DocKind::Post,
            peer_id: -1,
            peer_username: Some("test_chan".into()),
            peer_title: "Test Channel".into(),
            message_id: None,
            url: format!("https://t.me/test_chan/{id}"),
            title: body.to_string(),
            body: body.to_string(),
            media_codes: vec![],
            media_meta: MediaMeta::default(),
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: String::new(),
            status: PEER_STATUS_INDEXED.to_string(),
            gate_reason: String::new(),
            views: 0,
            forwards: 0,
            replies: 0,
            impressions: 0,
            clicks: 0,
            simhash: 0,
            published_at: chrono::Utc::now(),
            indexed_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn tantivy_schema_matches_doc_mapping_contract() {
        let idx = TantivyLexicalIndex::open_or_in_ram(None).unwrap();
        let mapping = DocMapping::lexical_v4();
        let schema = idx.index.schema();
        for spec in &mapping.fields {
            let field = schema.get_field(&spec.name).unwrap_or_else(|_| panic!("missing field {}", spec.name));
            let entry = schema.get_field_entry(field);
            assert_eq!(entry.is_stored(), spec.stored, "stored mismatch for {}", spec.name);
            assert_eq!(entry.is_indexed(), spec.indexed, "indexed mismatch for {}", spec.name);
            assert_eq!(entry.is_fast(), spec.fast, "fast mismatch for {}", spec.name);
        }
    }

    #[test]
    fn projected_annotation_fields_are_indexed_for_filtering() {
        let idx = TantivyLexicalIndex::open_or_in_ram(None).unwrap();
        let mut video = doc("msg:-1:1", "alpha clip");
        video.doc_kind = DocKind::Video;
        video.is_nsfw = true;
        let mut photo = doc("msg:-1:2", "alpha photo");
        photo.doc_kind = DocKind::Photo;
        idx.upsert_documents(&[video, photo]).unwrap();
        let searcher = idx.reader.searcher();

        let video_term = Term::from_field_text(idx.f_media_kind, "video");
        let hits = searcher
            .search(&TermQuery::new(video_term, IndexRecordOption::Basic), &TopDocs::with_limit(10).order_by_score())
            .unwrap();
        assert_eq!(hits.len(), 1, "media_kind term filter keeps only the video");

        let adult = Term::from_field_u64(idx.f_risk_bits, sousou_core::RISK_BIT_ADULT);
        let hits = searcher
            .search(&TermQuery::new(adult, IndexRecordOption::Basic), &TopDocs::with_limit(10).order_by_score())
            .unwrap();
        assert_eq!(hits.len(), 1, "risk_bits term filter matches the adult doc");
        // risk_tags（由 active 标注投影）也可直接做 term 过滤。
        let adult_tag = Term::from_field_text(idx.f_risk_tags, "adult");
        let tag_hits = idx.reader.searcher().search(&TermQuery::new(adult_tag, IndexRecordOption::Basic), &TopDocs::with_limit(10).order_by_score()).unwrap();
        assert_eq!(tag_hits.len(), 1, "risk_tags term filter matches the adult doc");

        let peer = Term::from_field_i64(idx.f_source_peer_id, -1);
        let hits = searcher
            .search(&TermQuery::new(peer, IndexRecordOption::Basic), &TopDocs::with_limit(10).order_by_score())
            .unwrap();
        assert_eq!(hits.len(), 2, "source_peer_id filter matches both docs from the peer");
    }

    #[tokio::test]
    async fn hidden_documents_are_prefiltered_before_the_top_k_limit() {
        let idx = TantivyLexicalIndex::open_or_in_ram(None).unwrap();
        let mut visible = doc("msg:-1:1", "alpha keyword");
        visible.status = PEER_STATUS_INDEXED.to_string();
        let mut hidden = doc("msg:-1:2", "alpha alpha alpha alpha keyword");
        hidden.status = PEER_STATUS_HIDDEN.to_string();
        idx.upsert_documents(&[visible, hidden]).unwrap();
        assert_eq!(idx.catalog_snapshot().active_split.as_ref().unwrap().generation, 1);
        let query = HydratedQuery {
            raw_query: "alpha".into(),
            normalized_text: "alpha".into(),
            ..Default::default()
        };
        let request = SearchRequest { raw_query: "alpha".into(), ..Default::default() };
        let hits = idx.retrieve(&query, &request, 1).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].document.doc_id, "msg:-1:1");
    }

    #[test]
    fn local_catalog_persists_commit_generations_and_history() {
        let dir = std::env::temp_dir().join(format!(
            "sousou_catalog_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.to_string_lossy().to_string();
        {
            let idx = TantivyLexicalIndex::open_or_in_ram(Some(&path)).unwrap();
            idx.upsert_documents(&[doc("msg:-1:1", "alpha")]).unwrap();
            let cat = idx.catalog_snapshot();
            assert_eq!(cat.doc_mapping_version, LEXICAL_MAPPING_VERSION);
            assert_eq!(cat.active_split.as_ref().unwrap().generation, 1);
            assert_eq!(cat.active_split.as_ref().unwrap().doc_count, 1);
        }
        {
            let idx = TantivyLexicalIndex::open_or_in_ram(Some(&path)).unwrap();
            assert_eq!(idx.catalog_snapshot().active_split.as_ref().unwrap().generation, 1);
            idx.upsert_documents(&[doc("msg:-1:2", "beta")]).unwrap();
            let cat = idx.catalog_snapshot();
            assert_eq!(cat.active_split.as_ref().unwrap().generation, 2);
            assert_eq!(cat.history.len(), 1);
            assert_eq!(cat.active_split.as_ref().unwrap().doc_count, 2);
            assert_eq!(idx.index_snapshot().doc_count, 2);
        }
        assert!(dir.join("catalog.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_upsert_commits_once_and_all_documents_are_searchable() {
        let idx = TantivyLexicalIndex::open_or_in_ram(None).unwrap();
        idx.upsert_documents(&[doc("msg:-1:1", "alpha keyword"), doc("msg:-1:2", "beta keyword")])
            .unwrap();
        assert_eq!(idx.reader.searcher().num_docs(), 2);

        let q = TermQuery::new(
            Term::from_field_text(idx.f_doc_id, "msg:-1:2"),
            IndexRecordOption::Basic,
        );
        let hits = idx.reader.searcher().search(&q, &tantivy::collector::Count).unwrap();
        assert_eq!(hits, 1);

        idx.remove_documents(&["msg:-1:1".to_string()]).unwrap();
        assert_eq!(idx.reader.searcher().num_docs(), 1);
    }
}
impl crate::ports::LexicalIndex for TantivyLexicalIndex {
    fn upsert_document(&self, doc: &IndexedDocument) -> Result<()> {
        TantivyLexicalIndex::upsert_document(self, doc)
    }
    fn upsert_documents(&self, docs: &[IndexedDocument]) -> Result<()> {
        TantivyLexicalIndex::upsert_documents(self, docs)
    }
    fn upsert_document_projected(&self, doc: &IndexedDocument, projection: &sousou_core::DocumentProjection) -> Result<()> {
        TantivyLexicalIndex::upsert_document_projected(self, doc, projection)
    }
    fn upsert_documents_projected(&self, docs: &[(&IndexedDocument, &sousou_core::DocumentProjection)]) -> Result<()> {
        TantivyLexicalIndex::upsert_documents_projected(self, docs)
    }
    fn remove_documents(&self, doc_ids: &[String]) -> Result<()> {
        TantivyLexicalIndex::remove_documents(self, doc_ids)
    }
}
