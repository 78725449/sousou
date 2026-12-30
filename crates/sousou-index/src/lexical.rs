//! Tantivy 词法索引（`TantivyLexicalIndex`）：写入、检索与快照。

use crate::catalog::LocalIndexCatalog;
use async_trait::async_trait;
use parking_lot::Mutex;
use sousou_core::*;
use std::collections::{BTreeSet, HashMap};
use std::ops::Bound;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tantivy::collector::{Count, TopDocs};
use tantivy::query::{BooleanQuery, Occur, Query, QueryParser, RangeQuery, TermQuery};
use tantivy::schema::{
    Field, IndexRecordOption, NumericOptions, Schema, TextFieldIndexing, TextOptions, Value, FAST, STORED, STRING,
};
use crate::analyzer::TantivyAnalyzer;
use tantivy::{doc, Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

#[derive(Clone)]
struct LexicalFields {
    f_doc_id: Field,
    f_doc_kind: Field,
    f_is_indexed: Field,
    f_posted_at: Field,
    f_category: Field,
    f_tier: Field,
    f_language: Field,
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

/// 被钉住的 Tantivy 查询快照：Searcher + 字段句柄 + 捕获时的 catalog 世代。
/// 在本次查询的召回/排序期间，并发 commit/reload 不会改变它看到的数据。
struct TantivyLexicalSnapshot {
    index: Index,
    searcher: tantivy::Searcher,
    generation: u64,
    fields: LexicalFields,
}

/// Twitter `Earlybird` equivalent: real-time inverted index powered by Tantivy + custom Chinese/Code tokenizer.
pub struct TantivyLexicalIndex {
    index: Index,
    reader: IndexReader,
    writer: Mutex<IndexWriter>,
    catalog: LocalIndexCatalog,
    fields: LexicalFields,
    /// 隐藏立即生效；物理删除延迟到宽限期之后（必须大于游标 TTL）。
    delete_grace: Duration,
}

impl TantivyLexicalIndex {
    pub fn open_or_in_ram(dir_path: Option<&str>) -> Result<Self> {
        Self::open_with_profile(dir_path, active_analyzer_profile())
    }

    #[cfg(test)]
    fn open_with_grace(dir_path: Option<&str>, delete_grace: Duration) -> Result<Self> {
        let profile = active_analyzer_profile();
        let effective = dir_path.map(|d| profile.effective_index_dir(d));
        Self::open_at_with_profile(effective.as_deref(), delete_grace, None, profile)
    }

    /// 显式 profile（启动装配 / 测试 / 对比评测用）；非默认 profile 自动使用独立派生目录。
    pub fn open_with_profile(dir_path: Option<&str>, profile: AnalyzerProfileSpec) -> Result<Self> {
        let effective = dir_path.map(|d| profile.effective_index_dir(d));
        Self::open_at_with_profile(
            effective.as_deref(),
            sousou_core::index_delete_grace(),
            None,
            profile,
        )
    }

    /// B12：打开单个物理 shard 目录（shard_id 写入 catalog split_id / IndexSplit.shard_id）。
    pub fn open_or_in_ram_for_shard(dir_path: Option<&str>, shard_id: Option<&str>) -> Result<Self> {
        let profile = active_analyzer_profile();
        let effective = dir_path.map(|d| profile.effective_index_dir(d));
        Self::open_at_with_profile(
            effective.as_deref(),
            sousou_core::index_delete_grace(),
            shard_id,
            profile,
        )
    }

    /// 打开已解析好物理目录的索引（调用方负责 profile 目录隔离）。
    pub(crate) fn open_at_with_profile(
        dir_path: Option<&str>,
        delete_grace: Duration,
        shard_id: Option<&str>,
        profile: AnalyzerProfileSpec,
    ) -> Result<Self> {
        let mut schema_builder = Schema::builder();

        let text_indexing = TextFieldIndexing::default()
            .set_tokenizer(&profile.tokenizer)
            .set_index_option(IndexRecordOption::WithFreqsAndPositions);
        let text_opts = TextOptions::default().set_indexing_options(text_indexing);

        let f_doc_id = schema_builder.add_text_field("doc_id", STRING | STORED);
        let f_doc_kind = schema_builder.add_text_field("doc_kind", STRING | FAST);
        let f_is_indexed = schema_builder.add_text_field("is_indexed", STRING | FAST);
        let numeric_fast = NumericOptions::default().set_indexed().set_fast();
        let f_posted_at = schema_builder.add_u64_field("posted_at", numeric_fast.clone());
        let f_category = schema_builder.add_text_field("category", STRING | FAST);
        let f_tier = schema_builder.add_text_field("tier", STRING | FAST);
        let f_language = schema_builder.add_text_field("language", STRING | FAST);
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
            .register(&profile.tokenizer, TantivyAnalyzer::new(profile.clone()));

        let writer = index
            .writer(50_000_000)
            .map_err(|e| SousouError::Index(format!("create tantivy writer failed: {e}")))?;

        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .map_err(|e| SousouError::Index(format!("create tantivy reader failed: {e}")))?;

        let catalog = LocalIndexCatalog::open_for_shard(LEXICAL_INDEX_NAME, profile.mapping_version, dir_path, shard_id);

        let fields = LexicalFields {
            f_doc_id,
            f_doc_kind,
            f_is_indexed,
            f_posted_at,
            f_category,
            f_tier,
            f_language,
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
        };
        Ok(Self {
            index,
            reader,
            writer: Mutex::new(writer),
            catalog,
            fields,
            delete_grace,
        })
    }

    /// 单文档写入：内部委托批量实现，一次 commit（供重建 / 测试等直接调用方）。
    pub fn upsert_document(&self, doc: &IndexedDocument) -> Result<Option<PublishReceipt>> {
        self.upsert_documents(std::slice::from_ref(doc))
    }

    /// 已算好投影的单文档写入（入库主链使用：规则只算一次，投影随文档一起落索引）。
    pub fn upsert_document_projected(
        &self,
        doc: &IndexedDocument,
        projection: &sousou_core::DocumentProjection,
    ) -> Result<Option<PublishReceipt>> {
        self.upsert_documents_projected(&[(doc, projection)])
    }

    fn write_document_to_writer(
        &self,
        writer: &mut IndexWriter,
        doc: &IndexedDocument,
        projection: &sousou_core::DocumentProjection,
    ) -> Result<()> {
        let payload = serde_json::to_string(doc)
            .map_err(|e| SousouError::Index(format!("serialize doc failed: {e}")))?;
        writer.delete_term(Term::from_field_text(self.fields.f_doc_id, &doc.doc_id));
        let mut tdoc = doc!(
            self.fields.f_doc_id => doc.doc_id.as_str(),
            self.fields.f_doc_kind => doc.doc_kind.as_str(),
            self.fields.f_is_indexed => if doc.is_indexed() { "1" } else { "0" },
            self.fields.f_title => doc.title.as_str(),
            self.fields.f_peer_title => doc.peer_title.as_str(),
            self.fields.f_body => doc.body.as_str(),
            self.fields.f_payload_json => payload,
        );
        let media_kind = match doc.doc_kind {
            DocKind::Video => "video",
            DocKind::Photo => "photo",
            DocKind::Audio => "audio",
            DocKind::File => "file",
            DocKind::Sticker => "sticker",
            _ => "none",
        };
        let has_media = if matches!(
            doc.doc_kind,
            DocKind::Video | DocKind::Photo | DocKind::Audio | DocKind::File | DocKind::Sticker
        ) {
            "1"
        } else {
            "0"
        };
        tdoc.add_u64(
            self.fields.f_posted_at,
            doc.published_at.timestamp().max(0) as u64,
        );
        let category = doc.doc_kind.branch();
        let tier = if doc.tier.trim().is_empty() {
            "none".to_string()
        } else {
            doc.tier.trim().to_ascii_uppercase()
        };
        let language = detect_document_language(&format!("{} {}", doc.title, doc.body));
        tdoc.add_text(self.fields.f_category, category);
        tdoc.add_text(self.fields.f_tier, tier.as_str());
        tdoc.add_text(self.fields.f_language, language);
        tdoc.add_text(self.fields.f_media_kind, media_kind);
        tdoc.add_text(self.fields.f_has_media, has_media);
        tdoc.add_u64(self.fields.f_risk_bits, projection.risk_bits);
        for tag in &projection.risk_tags {
            tdoc.add_text(self.fields.f_risk_tags, tag.as_str());
        }
        tdoc.add_i64(self.fields.f_source_peer_id, doc.peer_id);
        for code in &doc.media_codes {
            tdoc.add_text(self.fields.f_media_codes, code.to_ascii_uppercase());
        }
        writer
            .add_document(tdoc)
            .map(|_| ())
            .map_err(|e| SousouError::Index(format!("tantivy add_document failed: {e}")))
    }

    /// 批量写入（规则标注已由调用方统一计算，risk_bits / risk_tags 直接投影）：一次 commit + reader reload。
    /// Tantivy 面向批量提交；逐条 commit 会制造大量小段并拖慢全量采集。
    pub fn upsert_documents_projected(
        &self,
        docs: &[(&IndexedDocument, &sousou_core::DocumentProjection)],
    ) -> Result<Option<PublishReceipt>> {
        if docs.is_empty() {
            return Ok(None);
        }
        let _ = self.purge_expired_deletions();
        let mut writer = self.writer.lock();
        let mut min_ts = u64::MAX;
        let mut max_ts = 0u64;
        let mut tags: BTreeSet<String> = BTreeSet::new();
        let mut doc_ids: Vec<String> = Vec::with_capacity(docs.len());
        for (doc, projection) in docs {
            let ts = doc.published_at.timestamp().max(0) as u64;
            min_ts = min_ts.min(ts);
            max_ts = max_ts.max(ts);
            tags.insert(doc.doc_kind.as_str().to_string());
            doc_ids.push(doc.doc_id.clone());
            self.write_document_to_writer(&mut writer, doc, projection)?;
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
        // 同一文档被重新写入（例如索引开关重新打开）时，取消它的待物理删除标记。
        let pending: Vec<PendingIndexDelete> = self
            .catalog
            .snapshot()
            .pending_deletes
            .into_iter()
            .filter(|p| !doc_ids.iter().any(|id| id == &p.doc_id))
            .collect();
        let cat = self.catalog.record_commit_with_pending(
            self.reader.searcher().num_docs(),
            time_range,
            tags.into_iter().collect(),
            Some(pending),
        );
        let committed_at = chrono::Utc::now();
        let active = cat.active_split.as_ref();
        let receipt = PublishReceipt {
            index_name: cat.index_name.clone(),
            generation: active.map(|s| s.generation).unwrap_or(0),
            doc_count: active.map(|s| s.doc_count).unwrap_or(0),
            batch_docs: docs.len(),
            committed_at,
            node_id: active
                .and_then(|s| s.node_id.clone())
                .unwrap_or_else(|| "node-0".to_string()),
        };
        drop(writer);
        Ok(Some(receipt))
    }

    fn load_doc_from_searcher(
        &self,
        searcher: &tantivy::Searcher,
        doc_id: &str,
    ) -> Option<IndexedDocument> {
        let term = Term::from_field_text(self.fields.f_doc_id, doc_id);
        let query = TermQuery::new(term, IndexRecordOption::Basic);
        let top = searcher
            .search(&query, &TopDocs::with_limit(1).order_by_score())
            .ok()?;
        let (_, addr) = top.first()?;
        let retrieved = searcher.doc::<TantivyDocument>(*addr).ok()?;
        let json = retrieved
            .get_first(self.fields.f_payload_json)
            .and_then(|v| v.as_str())?;
        serde_json::from_str::<IndexedDocument>(json).ok()
    }

    /// 宽限期到期后的物理删除。隐藏已在 `remove_documents` 时立即生效，
    /// 这里只回收不再被任何游标依赖的索引项；可重复调用（幂等）。
    pub fn purge_expired_deletions(&self) -> Result<usize> {
        let now = chrono::Utc::now();
        let due_ids: Vec<String> = self
            .catalog
            .snapshot()
            .pending_deletes
            .into_iter()
            .filter(|p| p.purge_after <= now)
            .map(|p| p.doc_id)
            .collect();
        if due_ids.is_empty() {
            return Ok(0);
        }
        let mut writer = self.writer.lock();
        let all_pending = self.catalog.snapshot().pending_deletes;
        let searcher = self.reader.searcher();
        let mut delete_ids: Vec<String> = Vec::new();
        for id in &due_ids {
            // 防御性校验：如果同 ID 已被重新索引为可见文档，只清 pending，不误删新文档。
            let visible = self
                .load_doc_from_searcher(&searcher, id)
                .is_some_and(|doc| doc.is_indexed());
            if !visible {
                delete_ids.push(id.clone());
            }
        }
        let remaining: Vec<PendingIndexDelete> = all_pending
            .into_iter()
            .filter(|p| !due_ids.iter().any(|id| id == &p.doc_id))
            .collect();
        if delete_ids.is_empty() {
            self.catalog.record_commit_with_pending(
                self.reader.searcher().num_docs(),
                None,
                Vec::new(),
                Some(remaining),
            );
            drop(writer);
            return Ok(0);
        }
        for id in &delete_ids {
            writer.delete_term(Term::from_field_text(self.fields.f_doc_id, id));
        }
        writer
            .commit()
            .map_err(|e| SousouError::Index(format!("tantivy purge commit failed: {e}")))?;
        let _ = self.reader.reload();
        self.catalog.record_commit_with_pending(
            self.reader.searcher().num_docs(),
            None,
            Vec::new(),
            Some(remaining),
        );
        drop(writer);
        Ok(delete_ids.len())
    }

    /// B11：janitor 入口——清理宽限期到期的物理删除，并按留存策略裁剪 catalog 历史。
    pub fn run_janitor(&self, policy: &sousou_core::RetentionPolicy) -> Result<IndexJanitorReport> {
        let purged_deletes = self.purge_expired_deletions()?;
        let pruned_history = self.catalog.prune_history(policy.max_catalog_history);
        let cat = self.catalog.snapshot();
        Ok(IndexJanitorReport {
            purged_deletes,
            pruned_history,
            remaining_pending_deletes: cat.pending_deletes.len(),
            remaining_history: cat.history.len(),
            executed_at: Some(chrono::Utc::now()),
        })
    }
    /// 立即隐藏、延迟物理删除（删除宽限期 > 游标 TTL）。
    /// 旧游标读取自己请求时钉住的快照包，因此不受这次隐藏/删除影响；新搜索立即看不到。
    pub fn remove_documents(&self, doc_ids: &[String]) -> Result<()> {
        if doc_ids.is_empty() {
            return Ok(());
        }
        let _ = self.purge_expired_deletions();
        let mut writer = self.writer.lock();
        let now = chrono::Utc::now();
        let grace = chrono::Duration::from_std(self.delete_grace)
            .unwrap_or_else(|_| chrono::Duration::seconds(DEFAULT_INDEX_DELETE_GRACE_SECS as i64));
        let purge_after = now + grace;
        let searcher = self.reader.searcher();
        let mut changed = false;
        let mut new_pending: Vec<PendingIndexDelete> = Vec::new();
        for id in doc_ids {
            let Some(mut doc) = self.load_doc_from_searcher(&searcher, id) else {
                continue;
            };
            if doc.is_indexed() {
                doc.status = PEER_STATUS_HIDDEN.to_string();
                self.write_document_to_writer(
                    &mut writer,
                    &doc,
                    &sousou_core::DocumentProjection::default(),
                )?;
                changed = true;
            }
            new_pending.push(PendingIndexDelete {
                doc_id: id.clone(),
                hidden_at: now,
                purge_after,
            });
        }
        if !changed && new_pending.is_empty() {
            drop(writer);
            return Ok(());
        }
        let existing = self.catalog.snapshot().pending_deletes;
        let mut pending = existing;
        for delete in new_pending {
            if let Some(slot) = pending.iter_mut().find(|p| p.doc_id == delete.doc_id) {
                if delete.purge_after > slot.purge_after {
                    slot.purge_after = delete.purge_after;
                }
            } else {
                pending.push(delete);
            }
        }
        if changed {
            writer
                .commit()
                .map_err(|e| SousouError::Index(format!("tantivy hide commit failed: {e}")))?;
            let _ = self.reader.reload();
            self.catalog.record_commit_with_pending(
                self.reader.searcher().num_docs(),
                None,
                Vec::new(),
                Some(pending),
            );
        } else {
            self.catalog.queue_deletes(pending);
        }
        drop(writer);
        Ok(())
    }

    /// 在当前 writer 锁保护下钉住 searcher 与 catalog 世代，供一次查询稳定读取。
    pub fn pin_current_snapshot(&self) -> Arc<dyn CandidateSnapshot> {
        let _ = self.purge_expired_deletions();
        let _guard = self.writer.lock();
        let cat = self.catalog.snapshot();
        let generation = cat.active_split.as_ref().map(|s| s.generation).unwrap_or(0);
        let searcher = self.reader.searcher();
        Arc::new(TantivyLexicalSnapshot {
            index: self.index.clone(),
            searcher,
            generation,
            fields: self.fields.clone(),
        })
    }

    /// B06：按本地 fast field 聚合 facet 计数；只统计未删除文档，按数量降序、值字典序返回。
    pub fn facet_counts(&self, field_name: &str) -> Result<Vec<(String, usize)>> {
        let searcher = self.reader.searcher();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for segment in searcher.segment_readers() {
            let Some(column) = segment
                .fast_fields()
                .str(field_name)
                .map_err(|e| SousouError::Index(format!("facet field {field_name}: {e}")))?
            else {
                continue;
            };
            let alive = segment.alive_bitset();
            for doc_id in 0..segment.max_doc() {
                if alive.is_some_and(|bits| !bits.is_alive(doc_id)) {
                    continue;
                }
                for ord in column.term_ords(doc_id) {
                    let mut value = String::new();
                    if column
                        .ord_to_str(ord, &mut value)
                        .map_err(|e| SousouError::Index(format!("facet decode failed: {e}")))?
                    {
                        *counts.entry(value).or_default() += 1;
                    }
                }
            }
        }
        let mut pairs: Vec<(String, usize)> = counts.into_iter().collect();
        pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(pairs)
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

    fn peer_filter_clauses(&self, peer_id: i64) -> Vec<(Occur, Box<dyn Query>)> {
        vec![
            (
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_i64(self.fields.f_source_peer_id, peer_id),
                    IndexRecordOption::Basic,
                )),
            ),
            (
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(self.fields.f_is_indexed, "1"),
                    IndexRecordOption::Basic,
                )),
            ),
        ]
    }

    fn peer_index_stats_one(
        &self,
        searcher: &tantivy::Searcher,
        peer_id: i64,
    ) -> Result<PeerIndexStats> {
        let count = searcher
            .search(&BooleanQuery::new(self.peer_filter_clauses(peer_id)), &Count)
            .map_err(|e| SousouError::Index(format!("peer index count failed: {e}")))?;
        if count == 0 {
            return Ok(PeerIndexStats {
                peer_id,
                ..Default::default()
            });
        }
        let mut latest_clauses = self.peer_filter_clauses(peer_id);
        for card_kind in ["channel", "group"] {
            latest_clauses.push((
                Occur::MustNot,
                Box::new(TermQuery::new(
                    Term::from_field_text(self.fields.f_doc_kind, card_kind),
                    IndexRecordOption::Basic,
                )),
            ));
        }
        let top = searcher
            .search(
                &BooleanQuery::new(latest_clauses),
                &TopDocs::with_limit(1)
                    .order_by_fast_field::<u64>("posted_at", tantivy::Order::Desc),
            )
            .map_err(|e| SousouError::Index(format!("peer latest post query failed: {e}")))?;
        let (latest_post_at, latest_message_id) = if let Some((posted_secs, addr)) = top.first() {
            let fallback_at = posted_secs.and_then(|secs| {
                chrono::DateTime::<chrono::Utc>::from_timestamp(secs as i64, 0)
            });
            let parsed = searcher
                .doc::<TantivyDocument>(*addr)
                .ok()
                .and_then(|doc| {
                    doc.get_first(self.fields.f_payload_json)
                        .and_then(|v| v.as_str())
                        .and_then(|json| serde_json::from_str::<IndexedDocument>(json).ok())
                });
            match parsed {
                Some(doc) => (Some(doc.published_at), doc.message_id),
                None => (fallback_at, None),
            }
        } else {
            (None, None)
        };
        Ok(PeerIndexStats {
            peer_id,
            indexed_docs: count as u64,
            latest_post_at,
            latest_message_id,
        })
    }

    /// RI-05：按主体统计词法索引覆盖。只读倒排词典/fast field；
    /// 每个主体最多回读一条 stored 文档以提取最新 message_id，不扫全量 stored document。
    pub fn collect_peer_index_stats(
        &self,
        peer_ids: Option<&[i64]>,
    ) -> Result<Vec<PeerIndexStats>> {
        let searcher = self.reader.searcher();
        match peer_ids {
            Some(ids) => {
                let unique: BTreeSet<i64> = ids.iter().copied().collect();
                let mut out = Vec::with_capacity(unique.len());
                for peer_id in unique {
                    out.push(self.peer_index_stats_one(&searcher, peer_id)?);
                }
                Ok(out)
            }
            None => {
                let mut discovered = BTreeSet::new();
                for segment in searcher.segment_readers() {
                    let inv = segment
                        .inverted_index(self.fields.f_source_peer_id)
                        .map_err(|e| {
                            SousouError::Index(format!("peer term dictionary unavailable: {e}"))
                        })?;
                    let mut stream = inv.terms().stream().map_err(|e| {
                        SousouError::Index(format!("peer term dictionary stream failed: {e}"))
                    })?;
                    while stream.advance() {
                        let key = stream.key();
                        if let Ok(bytes) = <[u8; 8]>::try_from(key) {
                            discovered.insert(tantivy::u64_to_i64(u64::from_be_bytes(bytes)));
                        }
                    }
                }
                let mut out = Vec::with_capacity(discovered.len());
                for peer_id in discovered {
                    let stats = self.peer_index_stats_one(&searcher, peer_id)?;
                    if stats.indexed_docs > 0 {
                        out.push(stats);
                    }
                }
                Ok(out)
            }
        }
    }

    /// 批量写入：供重建 / 测试等未单独计算标注的调用方（内部只算一次标注）。
    pub fn upsert_documents(&self, docs: &[IndexedDocument]) -> Result<Option<PublishReceipt>> {
        if docs.is_empty() {
            return Ok(None);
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
}

#[async_trait]
impl CandidateSource for TantivyLexicalIndex {
    fn source_name(&self) -> &'static str {
        "tantivy_earlybird_lexical"
    }

    fn snapshot_generation(&self) -> Option<u64> {
        self.catalog.snapshot().active_split.map(|s| s.generation)
    }

    fn pin_snapshot(&self) -> Option<Arc<dyn CandidateSnapshot>> {
        Some(self.pin_current_snapshot())
    }

    async fn retrieve(
        &self,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        let searcher = self.reader.searcher();
        retrieve_with_searcher(&self.index, &searcher, &self.fields, query, request, limit).await
    }
}

#[async_trait]
impl CandidateSnapshot for TantivyLexicalSnapshot {
    fn source_name(&self) -> &'static str {
        "tantivy_earlybird_lexical"
    }

    fn snapshot_generation(&self) -> Option<u64> {
        Some(self.generation)
    }

    async fn retrieve(
        &self,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        retrieve_with_searcher(
            &self.index,
            &self.searcher,
            &self.fields,
            query,
            request,
            limit,
        )
        .await
    }
}

/// `retrieve` 的 async 外壳：把整段 CPU/IO 密集的 tantivy 检索放到阻塞线程池，
/// 避免在 tokio worker 上同步跑 `search` / 逐条 `doc` / `serde_json::from_str`
/// （P-8）。`Index`（内部 `Arc`）、`Searcher`（`Arc<SearcherInner>`）、
/// `LexicalFields`（全部为 `Field` 句柄，`Copy`）都是 `Send + 'static`；
/// `HydratedQuery` / `SearchRequest` 克隆成 owned 后移入闭包。
async fn retrieve_with_searcher(
    index: &Index,
    searcher: &tantivy::Searcher,
    fields: &LexicalFields,
    query: &HydratedQuery,
    request: &SearchRequest,
    limit: usize,
) -> Result<Vec<RecalledCandidate>> {
    let index = index.clone();
    let searcher = searcher.clone();
    let fields = fields.clone();
    let query = query.clone();
    let request = request.clone();
    tokio::task::spawn_blocking(move || {
        retrieve_blocking(&index, &searcher, &fields, &query, &request, limit)
    })
    .await
    .map_err(|e| SousouError::Index(format!("tantivy retrieve join error: {e}")))?
}

/// 同步检索主体（只在阻塞线程池里跑）。
fn retrieve_blocking(
    index: &Index,
    searcher: &tantivy::Searcher,
    fields: &LexicalFields,
    query: &HydratedQuery,
    request: &SearchRequest,
    limit: usize,
) -> Result<Vec<RecalledCandidate>> {
    let mut parser = QueryParser::for_index(
        index,
        vec![fields.f_title, fields.f_peer_title, fields.f_body],
    );
    parser.set_field_boost(fields.f_title, 3.0);
    parser.set_field_boost(fields.f_peer_title, 1.8);
    parser.set_field_boost(fields.f_body, 1.0);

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
        let term = Term::from_field_text(fields.f_media_codes, &code.to_ascii_uppercase());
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
                    Term::from_field_text(fields.f_media_kind, kind.as_str()),
                    IndexRecordOption::Basic,
                )),
            ));
            must.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(fields.f_has_media, "1"),
                    IndexRecordOption::Basic,
                )),
            ));
        } else {
            must.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(fields.f_doc_kind, kind.as_str()),
                    IndexRecordOption::Basic,
                )),
            ));
        }
    } else if let Some(branch) = request.branch() {
        must.push((
            Occur::Must,
            Box::new(TermQuery::new(
                Term::from_field_text(fields.f_category, branch),
                IndexRecordOption::Basic,
            )),
        ));
    } else if let Some(cat) = request.category_filter {
        let cat_term = Term::from_field_text(fields.f_doc_kind, cat.as_str());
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
                Term::from_field_i64(fields.f_source_peer_id, peer_id),
                IndexRecordOption::Basic,
            )),
        ));
    }

    // 查询前可见性过滤（fast field）：hidden 文档不占 TopK 名额，也不依赖 TopK 后过滤。
    if let Some(category) = request.facet_value("category") {
        must.push((
            Occur::Must,
            Box::new(TermQuery::new(
                Term::from_field_text(fields.f_category, category),
                IndexRecordOption::Basic,
            )),
        ));
    }
    if let Some(tier) = request.facet_value("tier") {
        let tier = tier.to_ascii_uppercase();
        must.push((
            Occur::Must,
            Box::new(TermQuery::new(
                Term::from_field_text(fields.f_tier, &tier),
                IndexRecordOption::Basic,
            )),
        ));
    }
    if let Some(language) = request.facet_value("language") {
        let language = language.to_ascii_lowercase();
        must.push((
            Occur::Must,
            Box::new(TermQuery::new(
                Term::from_field_text(fields.f_language, &language),
                IndexRecordOption::Basic,
            )),
        ));
    }
    let (after, before) = request.time_range_filter();
    if after.is_some() || before.is_some() {
        let lower = after
            .map(|ts| Bound::Included(Term::from_field_u64(fields.f_posted_at, ts)))
            .unwrap_or(Bound::Unbounded);
        let upper = before
            .map(|ts| Bound::Included(Term::from_field_u64(fields.f_posted_at, ts)))
            .unwrap_or(Bound::Unbounded);
        must.push((Occur::Must, Box::new(RangeQuery::new(lower, upper))));
    }

    must.push((
        Occur::Must,
        Box::new(TermQuery::new(
            Term::from_field_text(fields.f_is_indexed, "1"),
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
                    Term::from_field_text(fields.f_risk_tags, tag),
                    IndexRecordOption::Basic,
                )),
            ));
        }
    }

    let root_query: Box<dyn Query> = Box::new(BooleanQuery::new(must));

    let top_docs = searcher
        .search(&root_query, &TopDocs::with_limit(limit).order_by_score())
        .map_err(|e| SousouError::Index(format!("tantivy search failed: {e}")))?;

    // 同分时按 doc_id 升序（2026-12-30）：Tantivy `TopDocs::order_by_score()` 对
    // BM25 同分的文档只按内部 doc 地址排，后台 merge 时机不同 → 名次会漂移。
    // `msg:-3101:1` 与 `msg:-3104:1` 同文同分 → lexical_rank 4/5 互换 →
    // rrf_base 差 15×(1/64−1/65)=0.0036058（pipeline_golden 0.896488 vs 0.900093）。
    let mut ranked: Vec<(f32, String, IndexedDocument)> = Vec::with_capacity(top_docs.len());
    for (score, doc_addr) in top_docs {
        if let Ok(retrieved) = searcher.doc::<TantivyDocument>(doc_addr) {
            if let Some(json_str) = retrieved
                .get_first(fields.f_payload_json)
                .and_then(|v| v.as_str())
            {
                if let Ok(doc) = serde_json::from_str::<IndexedDocument>(json_str) {
                    // 索引开关关闭（已隐藏）的内容不占召回名额：payload 里带着状态，直接跳过。
                    if !doc.is_indexed() {
                        continue;
                    }
                    ranked.push((score, doc.doc_id.clone(), doc));
                }
            }
        }
    }
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let out = ranked
        .into_iter()
        .enumerate()
        .map(|(rank_idx, (score, _id, doc))| RecalledCandidate {
            document: doc,
            lexical_rank: Some(rank_idx + 1),
            lexical_score: score as f64,
            vector_rank: None,
            vector_score: 0.0,
        })
        .collect();
    Ok(out)
}

#[async_trait]
impl crate::ports::IndexStatsPort for TantivyLexicalIndex {
    async fn peer_index_stats(&self, peer_ids: Option<&[i64]>) -> Result<Vec<PeerIndexStats>> {
        self.collect_peer_index_stats(peer_ids)
    }
}

#[async_trait]
impl crate::ports::LexicalIndex for TantivyLexicalIndex {
    async fn upsert_document(&self, doc: &IndexedDocument) -> Result<Option<PublishReceipt>> {
        TantivyLexicalIndex::upsert_document(self, doc)
    }
    async fn upsert_documents(&self, docs: &[IndexedDocument]) -> Result<Option<PublishReceipt>> {
        TantivyLexicalIndex::upsert_documents(self, docs)
    }
    async fn upsert_document_projected(
        &self,
        doc: &IndexedDocument,
        projection: &sousou_core::DocumentProjection,
    ) -> Result<Option<PublishReceipt>> {
        TantivyLexicalIndex::upsert_document_projected(self, doc, projection)
    }
    async fn upsert_documents_projected(
        &self,
        docs: &[(&IndexedDocument, &sousou_core::DocumentProjection)],
    ) -> Result<Option<PublishReceipt>> {
        TantivyLexicalIndex::upsert_documents_projected(self, docs)
    }
    async fn remove_documents(&self, doc_ids: &[String]) -> Result<()> {
        TantivyLexicalIndex::remove_documents(self, doc_ids)
    }
    async fn run_janitor(&self, policy: &sousou_core::RetentionPolicy) -> Result<IndexJanitorReport> {
        TantivyLexicalIndex::run_janitor(self, policy)
    }    async fn facet_counts(&self, field: &str) -> Result<Vec<(String, usize)>> {
        TantivyLexicalIndex::facet_counts(self, field)
    }

    async fn catalog_snapshot(&self) -> Option<IndexCatalog> {
        Some(self.catalog.snapshot())
    }

    async fn catalog_persist_stats(&self) -> Option<CatalogPersistStats> {
        Some(CatalogPersistStats {
            failures: self.catalog.persist_failures(),
            last_error: self.catalog.last_persist_error(),
        })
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
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: 0,
            published_at: chrono::Utc::now(),
            indexed_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn tantivy_schema_matches_doc_mapping_contract() {
        let idx = TantivyLexicalIndex::open_or_in_ram(None).unwrap();
        let mapping = DocMapping::lexical();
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

        let video_term = Term::from_field_text(idx.fields.f_media_kind, "video");
        let hits = searcher
            .search(&TermQuery::new(video_term, IndexRecordOption::Basic), &TopDocs::with_limit(10).order_by_score())
            .unwrap();
        assert_eq!(hits.len(), 1, "media_kind term filter keeps only the video");

        let adult = Term::from_field_u64(idx.fields.f_risk_bits, sousou_core::RISK_BIT_ADULT);
        let hits = searcher
            .search(&TermQuery::new(adult, IndexRecordOption::Basic), &TopDocs::with_limit(10).order_by_score())
            .unwrap();
        assert_eq!(hits.len(), 1, "risk_bits term filter matches the adult doc");
        // risk_tags（由 active 标注投影）也可直接做 term 过滤。
        let adult_tag = Term::from_field_text(idx.fields.f_risk_tags, "adult");
        let tag_hits = idx.reader.searcher().search(&TermQuery::new(adult_tag, IndexRecordOption::Basic), &TopDocs::with_limit(10).order_by_score()).unwrap();
        assert_eq!(tag_hits.len(), 1, "risk_tags term filter matches the adult doc");

        let peer = Term::from_field_i64(idx.fields.f_source_peer_id, -1);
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
    fn batch_upsert_commits_once_and_removed_documents_are_hidden_then_purged() {
        let idx = TantivyLexicalIndex::open_with_grace(None, std::time::Duration::ZERO).unwrap();
        idx.upsert_documents(&[
            doc("msg:-1:1", "alpha keyword"),
            doc("msg:-1:2", "beta keyword"),
        ])
        .unwrap();
        assert_eq!(idx.reader.searcher().num_docs(), 2);

        let q = TermQuery::new(
            Term::from_field_text(idx.fields.f_doc_id, "msg:-1:2"),
            IndexRecordOption::Basic,
        );
        let hits = idx
            .reader
            .searcher()
            .search(&q, &tantivy::collector::Count)
            .unwrap();
        assert_eq!(hits, 1);

        idx.remove_documents(&["msg:-1:1".to_string()]).unwrap();
        // Soft hide is immediate; physical delete waits for the grace period.
        let hidden = idx
            .load_doc_from_searcher(&idx.reader.searcher(), "msg:-1:1")
            .expect("hidden row remains in index during grace");
        assert!(
            !hidden.is_indexed(),
            "removed doc must be invisible to new searches"
        );
        assert_eq!(idx.reader.searcher().num_docs(), 2);
        assert_eq!(idx.catalog_snapshot().pending_deletes.len(), 1);
        assert_eq!(idx.purge_expired_deletions().unwrap(), 1);
        assert_eq!(idx.reader.searcher().num_docs(), 1);
        assert!(idx.catalog_snapshot().pending_deletes.is_empty());
    }

    #[tokio::test]
    async fn pinned_snapshot_keeps_old_generation_while_new_commits_land() {
        let idx = TantivyLexicalIndex::open_or_in_ram(None).unwrap();
        idx.upsert_documents(&[doc("msg:-1:1", "snapshotpin old")])
            .unwrap();
        let pinned = idx.pin_current_snapshot();
        assert_eq!(pinned.snapshot_generation(), Some(1));
        idx.upsert_documents(&[doc("msg:-1:2", "snapshotpin new")])
            .unwrap();
        assert_eq!(
            idx.catalog_snapshot()
                .active_split
                .as_ref()
                .unwrap()
                .generation,
            2
        );
        let query = HydratedQuery {
            raw_query: "snapshotpin".into(),
            normalized_text: "snapshotpin".into(),
            ..Default::default()
        };
        let request = SearchRequest {
            raw_query: "snapshotpin".into(),
            ..Default::default()
        };
        let old_hits = pinned.retrieve(&query, &request, 10).await.unwrap();
        assert_eq!(old_hits.len(), 1);
        assert_eq!(old_hits[0].document.doc_id, "msg:-1:1");
        let live_hits = idx.retrieve(&query, &request, 10).await.unwrap();
        assert_eq!(live_hits.len(), 2);
    }

    #[test]
    fn janitor_purges_expired_deletes_and_prunes_history() {
        let idx = TantivyLexicalIndex::open_with_grace(None, std::time::Duration::ZERO).unwrap();
        for i in 0..5 {
            let mut d = doc("msg:-7:1", "janitor alpha");
            d.tier = "F".into();
            d.title = format!("janitor alpha {i}");
            idx.upsert_documents(&[d]).unwrap();
        }
        idx.remove_documents(&["msg:-7:1".to_string()]).unwrap();
        let report = idx
            .run_janitor(&sousou_core::RetentionPolicy {
                max_catalog_history: 2,
            })
            .unwrap();
        assert!(report.purged_deletes >= 1, "{report:?}");
        assert!(report.pruned_history >= 1, "{report:?}");
        assert!(idx.catalog_snapshot().pending_deletes.is_empty());
        assert!(idx.catalog_snapshot().history.len() <= 2);
    }
    #[tokio::test]
    async fn fast_fields_phrase_exclude_range_and_facets_work() {
        let idx = TantivyLexicalIndex::open_or_in_ram(None).unwrap();
        let mut a = doc("msg:-1:1", "alpha beta gamma");
        a.doc_kind = DocKind::Video;
        a.tier = "F".into();
        a.published_at = chrono::DateTime::from_timestamp(1_000, 0).unwrap();
        let mut b = doc("msg:-1:2", "alpha delta");
        b.doc_kind = DocKind::Channel;
        b.tier = "G".into();
        b.published_at = chrono::DateTime::from_timestamp(2_000, 0).unwrap();
        let mut c = doc("msg:-1:3", "alpha beta gamma");
        c.doc_kind = DocKind::Video;
        c.tier = "F".into();
        c.published_at = chrono::DateTime::from_timestamp(3_000, 0).unwrap();
        let d = doc("msg:-1:4", "\u{4e2d}\u{6587} \u{6d4b}\u{8bd5}");
        idx.upsert_documents(&[a, b, c, d]).unwrap();

        let phrase = HydratedQuery {
            raw_query: "\"alpha beta\"".into(),
            normalized_text: "\"alpha beta\"".into(),
            ..Default::default()
        };
        let hits = idx.retrieve(&phrase, &SearchRequest::default(), 10).await.unwrap();
        assert_eq!(hits.len(), 2, "phrase matches only adjacent alpha beta docs");

        let excluded = HydratedQuery {
            raw_query: "alpha -delta".into(),
            normalized_text: "alpha -delta".into(),
            ..Default::default()
        };
        let hits = idx.retrieve(&excluded, &SearchRequest::default(), 10).await.unwrap();
        assert_eq!(hits.len(), 2, "exclude removes delta doc");
        assert!(hits.iter().all(|h| h.document.doc_id != "msg:-1:2"));

        let alpha = HydratedQuery {
            raw_query: "alpha".into(),
            normalized_text: "alpha".into(),
            ..Default::default()
        };
        let mut req = SearchRequest::default();
        req.facets.insert("tier".into(), "F".into());
        let hits = idx.retrieve(&alpha, &req, 10).await.unwrap();
        assert_eq!(hits.len(), 2, "tier facet filters at fast-field level");

        let mut range_req = SearchRequest::default();
        range_req.facets.insert("after".into(), "2000".into());
        range_req.facets.insert("before".into(), "3000".into());
        let hits = idx.retrieve(&alpha, &range_req, 10).await.unwrap();
        assert_eq!(hits.len(), 2, "posted_at range filters inclusive bounds");
        assert!(hits.iter().all(|h| h.document.published_at.timestamp() >= 2_000));

        let tiers = idx.facet_counts("tier").unwrap();
        assert!(tiers.iter().any(|(k, n)| k == "F" && *n == 2));
        assert!(tiers.iter().any(|(k, n)| k == "G" && *n == 1));
        let languages = idx.facet_counts("language").unwrap();
        assert!(languages.iter().any(|(k, n)| k == "en" && *n == 3));
        assert!(languages.iter().any(|(k, n)| k == "zh" && *n == 1));
        let categories = idx.facet_counts("category").unwrap();
        assert!(categories.iter().any(|(k, n)| k == "content" && *n == 3));
        assert!(categories.iter().any(|(k, n)| k == "channel" && *n == 1));
    }
}
