//! Stage 6 配额与分页：`SlotPolicy` / `SlotPlan` / `DiversityPolicy`（SimHash + 视频指纹折叠 + debunch）
//! 与 D/E/F/G 分层配额 `tier_quotas`。

use chrono::Utc;
use sousou_core::*;
use std::collections::HashMap;

use crate::simhash::hamming_distance;

/// 自然结果层级配额：10 个自然位默认 4D/3E/2F/1G，其他页大小按比例分配；
/// 广告从低到高扣减（G → F → E → D），占满整页时自然位为 0。
pub(super) fn tier_quotas(page_size: usize, ad_count: usize, base: [usize; 4]) -> [usize; 4] {
    let size = page_size.max(1);
    let mut quotas = [0usize; 4];
    if size == 10 {
        quotas = base;
    } else {
        let mut used = 0usize;
        let mut rem: Vec<(usize, usize)> = Vec::new();
        for (i, b) in base.iter().enumerate() {
            let exact = (*b * size) as f64 / 10.0;
            let floor = exact.floor() as usize;
            quotas[i] = floor;
            used += floor;
            rem.push((((exact - floor as f64) * 1000.0) as usize, i));
        }
        rem.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut k = 0;
        while used < size {
            quotas[rem[k % 4].1] += 1;
            used += 1;
            k += 1;
        }
    }
    let mut ads = ad_count.min(size);
    for i in (0..4).rev() {
        let take = ads.min(quotas[i]);
        quotas[i] -= take;
        ads -= take;
        if ads == 0 {
            break;
        }
    }
    quotas
}

pub(super) fn debunch_page(page: &mut Vec<RankedHit>) {
    if page.len() < 3 {
        return;
    }
    let mut remaining = std::mem::take(page);
    let mut arranged: Vec<RankedHit> = Vec::with_capacity(remaining.len());
    while !remaining.is_empty() {
        let avoid = arranged.last().map(|hit| hit.document.peer_id);
        let pos = remaining
            .iter()
            .position(|hit| Some(hit.document.peer_id) != avoid)
            .unwrap_or(0);
        arranged.push(remaining.remove(pos));
    }
    *page = arranged;
}

pub struct SlotPlan {
    /// 所有自然结果页（首页可能因广告少于 page_size；末页可不满）。
    pub pages: Vec<Vec<RankedHit>>,
    pub total_candidates: usize,
    pub ad_count_for_page: usize,
    pub keyword_rank_ad_count: usize,
}

/// B13：多样性/去重策略端口。默认实现等价于现有 SimHash/视频指纹折叠 + debunch。
pub trait DiversityPolicy: Send + Sync {
    /// 返回 candidate 与 selected 中第一个重复项的下标；None 表示保留。
    fn duplicate_of(
        &self,
        candidate: &RankedHit,
        selected: &[RankedHit],
        weights: &RankingWeights,
    ) -> Option<usize>;
    /// 页面级重排（默认实现执行 debunch）。
    fn reorder_page(&self, page: &mut Vec<RankedHit>);
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultDiversityPolicy;

impl DiversityPolicy for DefaultDiversityPolicy {
    fn duplicate_of(
        &self,
        candidate: &RankedHit,
        selected: &[RankedHit],
        weights: &RankingWeights,
    ) -> Option<usize> {
        selected.iter().position(|primary| {
            let text_clone = candidate.document.simhash != 0
                && primary.document.simhash != 0
                && hamming_distance(candidate.document.simhash, primary.document.simhash)
                    <= weights.simhash_hamming_threshold;
            let same_video_source = candidate.document.media_fingerprint != 0
                && candidate.document.media_fingerprint == primary.document.media_fingerprint;
            text_clone || same_video_source
        })
    }

    fn reorder_page(&self, page: &mut Vec<RankedHit>) {
        debunch_page(page);
    }
}
/// SlotPolicy：DiversitySelector（SimHash / 视频指纹折叠 + 同主体每页上限）
/// + 广告位扣减 + D/E/F/G 分层配额。一次性物化完整分页快照，之后翻页只读快照。
pub struct SlotPolicy;

impl SlotPolicy {
    pub async fn materialize(
        storage: &dyn StorageRepository,
        weights: &RankingWeights,
        page_size: usize,
        hydrated: &HydratedQuery,
        req: &SearchRequest,
        scored_hits: Vec<RankedHit>,
        tier_by_doc: &HashMap<String, u8>,
        tier_quotas_base: [usize; 4],
        has_top_ad: bool,
    ) -> SlotPlan {
        Self::materialize_with_diversity(
            storage,
            weights,
            page_size,
            hydrated,
            req,
            scored_hits,
            tier_by_doc,
            tier_quotas_base,
            has_top_ad,
            &DefaultDiversityPolicy,
        )
        .await
    }

    pub async fn materialize_with_diversity(
        storage: &dyn StorageRepository,
        weights: &RankingWeights,
        page_size: usize,
        hydrated: &HydratedQuery,
        req: &SearchRequest,
        scored_hits: Vec<RankedHit>,
        tier_by_doc: &HashMap<String, u8>,
        tier_quotas_base: [usize; 4],
        has_top_ad: bool,
        diversity: &dyn DiversityPolicy,
    ) -> SlotPlan {
        let w = weights;
        let page_size = page_size.max(1);
        let mut selected: Vec<RankedHit> = Vec::new();
        let mut peer_page_counts: HashMap<i64, usize> = HashMap::new();

        'cand_loop: for hit in scored_hits {
            // 6a. DiversityPolicy：默认实现为 SimHash/视频指纹折叠。
            if let Some(idx) = diversity.duplicate_of(&hit, &selected, w) {
                selected[idx].folded_similar_count += 1;
                continue 'cand_loop;
            }

            // 6b. Per-peer diversity cap within each page bucket
            if hydrated.forced_peer_username.is_none() {
                let page_bucket = selected.len() / page_size;
                let key = (page_bucket as i64) * 1_000_000_000_000 + hit.document.peer_id.abs();
                let count = peer_page_counts.entry(key).or_insert(0);
                if *count >= w.max_per_peer_per_page {
                    continue;
                }
                *count += 1;
            }

            selected.push(hit);
        }

        let keyword_norm = normalize_keyword(&req.raw_query);
        let mut keyword_rank_ad_count = 0usize;
        if !keyword_norm.is_empty() {
            let now = Utc::now();
            let candidates = storage
                .list_active_keyword_rank_candidates(&keyword_norm, now, 200)
                .await
                .unwrap_or_default();
            let best_keyword = candidates.first().map(|o| normalize_keyword(&o.keyword));
            keyword_rank_ad_count = candidates
                .into_iter()
                .filter(|o| Some(normalize_keyword(&o.keyword)) == best_keyword)
                .take(AD_KEYWORD_RANK_COUNT as usize)
                .filter(|o| o.rank_position.is_some() && !o.target_url.trim().is_empty())
                .count();
        }
        let ad_count_for_page = usize::from(has_top_ad) + keyword_rank_ad_count;

        let total_candidates = selected.len();
        let mut buckets: [std::collections::VecDeque<RankedHit>; 4] = Default::default();
        let mut unranked: std::collections::VecDeque<RankedHit> = std::collections::VecDeque::new();
        for hit in selected {
            let rank = tier_by_doc.get(&hit.document.doc_id).copied().unwrap_or(0);
            match rank {
                4 => buckets[0].push_back(hit),
                3 => buckets[1].push_back(hit),
                2 => buckets[2].push_back(hit),
                1 => buckets[3].push_back(hit),
                _ => unranked.push_back(hit),
            }
        }

        let mut pages: Vec<Vec<RankedHit>> = Vec::new();
        let mut page_no = 1usize;
        loop {
            let ad_n = if page_no == 1 { ad_count_for_page } else { 0 };
            let q = tier_quotas(page_size, ad_n, tier_quotas_base);
            let mut current: Vec<RankedHit> = Vec::new();
            for i in 0..4 {
                for _ in 0..q[i] {
                    if let Some(hit) = buckets[i].pop_front() {
                        current.push(hit);
                    }
                }
            }
            let want = page_size.saturating_sub(ad_n);
            while current.len() < want {
                let mut filled = false;
                for i in 0..4 {
                    if let Some(hit) = buckets[i].pop_front() {
                        current.push(hit);
                        filled = true;
                        break;
                    }
                }
                if !filled {
                    if let Some(hit) = unranked.pop_front() {
                        current.push(hit);
                        filled = true;
                    }
                }
                if !filled {
                    break;
                }
            }
            let has_more = buckets.iter().any(|b| !b.is_empty()) || !unranked.is_empty();
            if current.is_empty() && !has_more {
                break;
            }
            diversity.reorder_page(&mut current);
            pages.push(current);
            if !has_more {
                break;
            }
            page_no += 1;
            if page_no > 10_000 {
                break;
            }
        }

        SlotPlan {
            pages,
            total_candidates,
            ad_count_for_page,
            keyword_rank_ad_count,
        }
    }
}
