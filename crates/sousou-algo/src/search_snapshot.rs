//! 请求级搜索快照包与版本化游标存储（P0-2）。
//!
//! 首页请求完成召回、过滤、排序、槽位分配后，将最终页面物化进 `SearchSnapshotPack`；
//! 后续翻页只读取同一快照包，不再触碰索引/存储，因此并发写入或删除不会让翻页重漏。
//! 节点 0 用进程内有界 TTL 存储；未来多节点可把同一接口替换成 Redis/共享存储 adapter。

use parking_lot::Mutex;
use sousou_core::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 已物化的请求快照包：查询元信息 + 所有自然结果页 + 首页广告快照。
#[derive(Debug, Clone)]
pub struct SearchSnapshotPack {
    pub snapshot_id: String,
    pub snapshot_generation: u64,
    pub query_fingerprint: String,
    pub query: String,
    pub normalized_query: String,
    pub extracted_codes: Vec<String>,
    pub page_size: usize,
    pub total_candidates: usize,
    pub pages: Vec<Vec<RankedHit>>,
    pub top_ad: Option<SponsoredSlot>,
    pub button_sponsor: Option<SponsoredSlot>,
    pub ranked_ads: Vec<RankedAdSlot>,
    pub safe_ios_filtered_count: usize,
    pub degraded: bool,
    pub degraded_reason: Option<String>,
}

impl SearchSnapshotPack {
    pub fn total_pages(&self) -> usize {
        self.pages.len().max(1)
    }

    pub fn page_hits(&self, page_number: usize) -> &[RankedHit] {
        page_number
            .checked_sub(1)
            .and_then(|idx| self.pages.get(idx))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// 第 N 页游标的排序栅栏 = 第 N-1 页最后一条命中（`(score, doc_id)`）。
    pub fn fence_for_page(&self, page_number: usize) -> Option<SearchSortKey> {
        if page_number <= 1 {
            return None;
        }
        self.pages
            .get(page_number - 2)
            .and_then(|page| page.last())
            .map(SearchSortKey::from_ranked_hit)
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedSearchCursor {
    pub pack: Arc<SearchSnapshotPack>,
    pub record: SearchCursorRecord,
}

#[derive(Debug, Clone)]
struct StoredPack {
    pack: Arc<SearchSnapshotPack>,
    expires_at: Instant,
    created_at: Instant,
}

#[derive(Debug, Clone)]
struct StoredCursor {
    snapshot_id: String,
    record: SearchCursorRecord,
}

#[derive(Default)]
struct StoreInner {
    packs: HashMap<String, StoredPack>,
    cursors: HashMap<String, StoredCursor>,
}

/// 有界快照/游标存储。TTL 从首页快照创建时起算（绝对 TTL，不因翻页而无限续期）。
#[derive(Clone)]
pub struct SearchSnapshotStore {
    inner: Arc<Mutex<StoreInner>>,
    ttl: Duration,
    max_packs: usize,
}

impl SearchSnapshotStore {
    pub fn new(ttl: Duration, max_packs: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(StoreInner::default())),
            ttl,
            max_packs: max_packs.max(1),
        }
    }

    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    fn remove_pack_locked(inner: &mut StoreInner, snapshot_id: &str) {
        inner.packs.remove(snapshot_id);
        inner.cursors.retain(|_, c| c.snapshot_id != snapshot_id);
    }

    fn cleanup_locked(inner: &mut StoreInner, now: Instant) {
        let expired: Vec<String> = inner
            .packs
            .iter()
            .filter(|(_, bucket)| now >= bucket.expires_at)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            Self::remove_pack_locked(inner, &id);
        }
    }

    /// 保存一份新的请求快照包；超过容量时淘汰最早创建的包（其游标随之失效）。
    pub fn put_pack(&self, pack: Arc<SearchSnapshotPack>) {
        let now = Instant::now();
        let mut inner = self.inner.lock();
        Self::cleanup_locked(&mut inner, now);
        if !inner.packs.contains_key(&pack.snapshot_id) && inner.packs.len() >= self.max_packs {
            let oldest = inner
                .packs
                .iter()
                .min_by_key(|(_, bucket)| bucket.created_at)
                .map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                Self::remove_pack_locked(&mut inner, &id);
            }
        }
        inner.packs.insert(
            pack.snapshot_id.clone(),
            StoredPack {
                pack,
                expires_at: now + self.ttl,
                created_at: now,
            },
        );
    }

    /// 为指定页签发版本化游标 token；页码越界或快照已过期/被淘汰时返回 `None`。
    pub fn issue_page(&self, snapshot_id: &str, page_number: usize) -> Option<String> {
        let now = Instant::now();
        let mut inner = self.inner.lock();
        Self::cleanup_locked(&mut inner, now);
        let bucket = inner.packs.get(snapshot_id)?;
        let pack = bucket.pack.clone();
        if page_number == 0 || page_number > pack.total_pages() {
            return None;
        }
        let fence = pack.fence_for_page(page_number);
        let record = SearchCursorRecord {
            version: SEARCH_CURSOR_VERSION,
            snapshot_id: snapshot_id.to_string(),
            snapshot_generation: pack.snapshot_generation,
            page_number,
            page_size: pack.page_size,
            sort_key: fence,
            query_fingerprint: pack.query_fingerprint.clone(),
        };
        let prefix = cursor_token_prefix(SEARCH_CURSOR_VERSION);
        for _ in 0..8 {
            let token = format!(
                "{prefix}{}",
                &uuid::Uuid::new_v4().simple().to_string()[..16]
            );
            if !inner.cursors.contains_key(&token) {
                inner.cursors.insert(
                    token.clone(),
                    StoredCursor {
                        snapshot_id: snapshot_id.to_string(),
                        record,
                    },
                );
                return Some(token);
            }
        }
        None
    }

    /// 解析并校验游标：版本、TTL、查询指纹、页大小、快照世代与排序栅栏必须全部一致。
    pub fn resolve(&self, token: &str, query_fingerprint: &str) -> Result<ResolvedSearchCursor> {
        if !is_cursor_token_format(token) {
            return Err(SousouError::InvalidCursor(
                "unsupported or malformed cursor version".into(),
            ));
        }
        let now = Instant::now();
        let mut inner = self.inner.lock();
        Self::cleanup_locked(&mut inner, now);
        let Some(stored) = inner.cursors.get(token).cloned() else {
            return Err(SousouError::InvalidCursor(
                "cursor expired or unknown; send the query again".into(),
            ));
        };
        let Some(bucket) = inner.packs.get(&stored.snapshot_id) else {
            return Err(SousouError::InvalidCursor(
                "cursor snapshot expired; send the query again".into(),
            ));
        };
        let pack = bucket.pack.clone();
        let record = stored.record;
        if record.version != SEARCH_CURSOR_VERSION {
            return Err(SousouError::InvalidCursor(format!(
                "cursor version {} is not supported",
                record.version
            )));
        }
        if record.query_fingerprint != query_fingerprint {
            return Err(SousouError::InvalidCursor(
                "cursor does not match this query/filter/user".into(),
            ));
        }
        if record.page_size != pack.page_size {
            return Err(SousouError::InvalidCursor(
                "cursor page size mismatch".into(),
            ));
        }
        if record.snapshot_generation != pack.snapshot_generation {
            return Err(SousouError::InvalidCursor(
                "cursor snapshot generation mismatch".into(),
            ));
        }
        if record.page_number == 0 || record.page_number > pack.total_pages() {
            return Err(SousouError::InvalidCursor(
                "cursor page is outside the pinned snapshot".into(),
            ));
        }
        if record.sort_key != pack.fence_for_page(record.page_number) {
            return Err(SousouError::InvalidCursor(
                "cursor sort fence does not match the pinned snapshot".into(),
            ));
        }
        Ok(ResolvedSearchCursor { pack, record })
    }

    #[cfg(test)]
    pub fn stats(&self) -> (usize, usize) {
        let inner = self.inner.lock();
        (inner.packs.len(), inner.cursors.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use std::thread;

    fn hit(id: &str, score: f64) -> RankedHit {
        RankedHit {
            document: IndexedDocument {
                doc_id: id.into(),
                doc_kind: DocKind::Post,
                peer_id: -1,
                peer_username: Some("snap_chan".into()),
                peer_title: "Snap".into(),
                message_id: Some(1),
                url: format!("https://t.me/snap_chan/{id}"),
                title: id.into(),
                body: id.into(),
                media_codes: vec![],
                media_meta: MediaMeta::default(),
                media_fingerprint: 0,
                is_nsfw: false,
                has_vector: false,
                tier: String::new(),
                views: 0,
                forwards: 0,
                replies: 0,
                reactions: 0,                impressions: 0,
                clicks: 0,
                simhash: 0,
                status: PEER_STATUS_INDEXED.into(),
                gate_reason: String::new(),
                published_at: Utc::now(),
                indexed_at: Utc::now(),
            },
            peer_tgcred: 0.0,
            peer_member_count: 1,
            impersonation_warning: false,
            is_short_preview_clip: false,
            folded_similar_count: 0,
            score,
            breakdown: None,
        }
    }

    fn pack() -> Arc<SearchSnapshotPack> {
        Arc::new(SearchSnapshotPack {
            snapshot_id: "snap-1".into(),
            snapshot_generation: 7,
            query_fingerprint: "fp-1".into(),
            query: "alpha".into(),
            normalized_query: "alpha".into(),
            extracted_codes: vec![],
            page_size: 2,
            total_candidates: 4,
            pages: vec![vec![hit("a", 0.9), hit("b", 0.8)], vec![hit("c", 0.7)]],
            top_ad: None,
            button_sponsor: None,
            ranked_ads: vec![],
            safe_ios_filtered_count: 0,
            degraded: false,
            degraded_reason: None,
        })
    }

    #[test]
    fn cursor_round_trip_validates_version_fingerprint_and_sort_fence() {
        let store = SearchSnapshotStore::new(Duration::from_secs(60), 4);
        store.put_pack(pack());
        let token = store.issue_page("snap-1", 2).expect("page 2 cursor");
        assert!(is_cursor_token_format(&token));
        let resolved = store.resolve(&token, "fp-1").unwrap();
        assert_eq!(resolved.record.page_number, 2);
        assert_eq!(
            resolved.record.sort_key,
            Some(SearchSortKey::from_ranked_hit(&hit("b", 0.8)))
        );
        assert!(
            store.resolve(&token, "fp-other").is_err(),
            "fingerprint mismatch must fail"
        );
        let brutal = format!(
            "{}0000000000000000",
            cursor_token_prefix(SEARCH_CURSOR_VERSION)
        );
        if brutal != token {
            assert!(store.resolve(&brutal, "fp-1").is_err());
        }
        assert!(store.resolve("c2-0123456789abcdef", "fp-1").is_err());
    }

    #[test]
    fn cursor_expires_with_absolute_ttl_and_eviction_bounds_memory() {
        let store = SearchSnapshotStore::new(Duration::from_millis(25), 1);
        store.put_pack(pack());
        let token = store.issue_page("snap-1", 2).unwrap();
        thread::sleep(Duration::from_millis(40));
        assert!(store.resolve(&token, "fp-1").is_err());
        assert_eq!(store.stats(), (0, 0));

        store.put_pack(pack());
        let mut second = (*pack()).clone();
        second.snapshot_id = "snap-2".into();
        store.put_pack(Arc::new(second));
        assert_eq!(
            store.stats().0,
            1,
            "oldest pack evicted when capacity is exceeded"
        );
        let new_token = store.issue_page("snap-2", 2).expect("new pack cursor");
        assert!(store.resolve(&new_token, "fp-1").is_ok());
    }
}
