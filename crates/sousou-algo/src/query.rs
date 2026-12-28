//! 阶段 1 查询水合（QueryHydrator）：归一化、向量化、主体画像与查询缓存。

use crate::resource_pool::ResourcePool;
use crate::video_vertical::{infer_nsfw_content, SafetySentinel};
use sousou_core::{Embedder, HydratedQuery, Result, SearchRequest, StorageRepository};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

/// How long a search waits for its query vector. A slow or unreachable embedding API then
/// costs one search its semantic half (it runs lexical-only) instead of stalling it.
const QUERY_VECTOR_TIMEOUT: Duration = Duration::from_millis(1500);
/// Popular searches repeat; their vectors are kept (cleared wholesale when full).
const QUERY_VECTOR_CACHE_MAX: usize = 20_000;
static QUERY_VECTORS: LazyLock<parking_lot::Mutex<HashMap<String, Arc<Vec<f32>>>>> =
    LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));
/// Single-flight：同一个归一化查询向量只允许一个后台嵌入任务在飞。
static QUERY_VECTORS_INFLIGHT: LazyLock<parking_lot::Mutex<HashSet<String>>> =
    LazyLock::new(|| parking_lot::Mutex::new(HashSet::new()));
/// 外部嵌入资源池（P0-3）：按可配置并发上限分池，不设全局搜索总闸。
static QUERY_EMBED_POOL: LazyLock<ResourcePool> =
    LazyLock::new(|| ResourcePool::from_env("SEARCH_EMBED_CONCURRENCY", 32));

/// B05: snapshot of the query-embedding resource pool for runtime observability.
pub fn embedding_pool_metrics() -> sousou_core::ResourcePoolMetrics {
    QUERY_EMBED_POOL.snapshot()
}

/// The query's vector: from cache, or from the embedder within `QUERY_VECTOR_TIMEOUT`.
/// A call that runs past the limit keeps going in the background and fills the cache, so
/// the next search for the same words gets its semantic half;同一查询并发只发起一次嵌入。
pub async fn cached_query_vector(emb: Arc<dyn Embedder>, text: &str) -> Option<Vec<f32>> {
    if let Some(v) = QUERY_VECTORS.lock().get(text) {
        return Some(v.as_ref().clone());
    }
    let key = text.to_string();
    let spawn = {
        let mut inflight = QUERY_VECTORS_INFLIGHT.lock();
        if inflight.insert(key.clone()) {
            true
        } else {
            false
        }
    };
    if spawn {
        // 守卫：spawn 出去的任务可能整个被取消 / 运行时被销毁（测试、进程退出），
        // 那样任务里的 `remove` 永远不会执行 —— 这个 key 会永远留在 inflight 里，
        // 之后同文本查询每次都等满超时拿 None（丢向量分项）。Drop 兜底保证一定清掉。
        struct InflightGuard(String);
        impl Drop for InflightGuard {
            fn drop(&mut self) {
                QUERY_VECTORS_INFLIGHT.lock().remove(&self.0);
            }
        }
        let bg_key = key.clone();
        let guard = InflightGuard(bg_key.clone());
        tokio::spawn(async move {
            let result = QUERY_EMBED_POOL.run(emb.embed_query(&bg_key)).await.ok();
            if let Some(v) = result {
                let mut cache = QUERY_VECTORS.lock();
                if cache.len() >= QUERY_VECTOR_CACHE_MAX {
                    cache.clear();
                }
                cache.insert(bg_key.clone(), Arc::new(v));
            }
            drop(guard);
        });
    }
    let deadline = Instant::now() + QUERY_VECTOR_TIMEOUT;
    loop {
        if let Some(v) = QUERY_VECTORS.lock().get(&key) {
            return Some(v.as_ref().clone());
        }
        let still_inflight = QUERY_VECTORS_INFLIGHT.lock().contains(&key);
        if !still_inflight {
            // Re-check cache after seeing inflight cleared (avoid missing the insert).
            if let Some(v) = QUERY_VECTORS.lock().get(&key) {
                return Some(v.as_ref().clone());
            }
            return None;
        }
        if Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// High-frequency Traditional -> Simplified Chinese character normalization table
/// covering common Telegram search terms (社群/视频/资源/金融/科技/番号词汇).
pub fn normalize_cjk(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            '頻' => '频', '道' => '道', '群' => '群', '組' => '组', '視' => '视', '資' => '资',
            '源' => '源', '電' => '电', '影' => '影', '動' => '动', '漫' => '漫', '無' => '无',
            '碼' => '码', '國' => '国', '產' => '产', '亞' => '亚', '洲' => '洲', '歐' => '欧',
            '美' => '美', '倫' => '伦', '理' => '理', '劇' => '剧', '情' => '情', '線' => '线',
            '觀' => '观', '看' => '看', '長' => '长', '處' => '处', '絲' => '丝', '襪' => '袜',
            '雙' => '双', '飛' => '飞', '網' => '网', '紅' => '红', '洩' => '泄', '門' => '门',
            '幣' => '币', '鏈' => '链', '區' => '区', '塊' => '块', '錢' => '钱', '實' => '实',
            '戰' => '战', '開' => '开', '發' => '发', '軟' => '软', '體' => '体', '學' => '学',
            '習' => '习', '課' => '课', '程' => '程', '書' => '书', '籍' => '籍', '圖' => '图',
            '語' => '语', '數' => '数', '據' => '据', '庫' => '库', '號' => '号', '會' => '会',
            '員' => '员', '專' => '专', '屬' => '属', '極' => '极', '速' => '速', '搜' => '搜',
            '索' => '索', '機' => '机', '器' => '器', '論' => '论', '壇' => '坛', '導' => '导',
            '航' => '航', '薦' => '荐', '熱' => '热', '點' => '点', '選' => '选', '輯' => '辑',
            c => c.to_ascii_lowercase(),
        };
        out.push(mapped);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub struct QueryHydrator {
    storage: Arc<dyn StorageRepository>,
    embedder: Option<Arc<dyn Embedder>>,
}

impl QueryHydrator {
    pub fn new(storage: Arc<dyn StorageRepository>, embedder: Option<Arc<dyn Embedder>>) -> Self {
        Self { storage, embedder }
    }

    pub async fn hydrate(&self, req: &SearchRequest) -> Result<HydratedQuery> {
        SafetySentinel::check_query(&req.raw_query)?;

        let mut working = req.raw_query.trim().to_string();
        let mut forced_peer_username = None;

        // Parse optional `chat:@username` or `from:username` operator
        let mut kept_parts = Vec::new();
        for tok in working.split_whitespace() {
            if let Some(rest) = tok.strip_prefix("chat:").or_else(|| tok.strip_prefix("from:")) {
                let clean = rest.trim_start_matches('@').to_ascii_lowercase();
                if !clean.is_empty() {
                    forced_peer_username = Some(clean);
                    continue;
                }
            }
            kept_parts.push(tok);
        }
        working = kept_parts.join(" ");

        let forced_peer_id = match &forced_peer_username {
            Some(u) => self
                .storage
                .find_peer_by_username(u)
                .await
                .ok()
                .flatten()
                .map(|p| p.id),
            None => None,
        };
        let extracted_codes = crate::vertical::current().extract_entities(&working);
        let normalized_text = normalize_cjk(&working);
        let expanded_terms = crate::vertical::current().synonyms(&normalized_text);
        let inferred_nsfw_intent = infer_nsfw_content(&normalized_text, &extracted_codes);

        let user_category_affinity = if let Some(uid) = req.tg_user_id {
            self.storage.get_user_category_affinity(uid).await.unwrap_or_default()
        } else {
            Default::default()
        };
        // Taste for adult content: read it, and let an adult search count toward it.
        let adult_affinity = match req.tg_user_id {
            Some(uid) => {
                if inferred_nsfw_intent {
                    let _ = self.storage.record_adult_signal(uid, true, 1).await;
                }
                self.storage.get_adult_affinity(uid).await.ok()
            }
            None => None,
        };

        let query_vector = match &self.embedder {
            Some(emb) if !normalized_text.is_empty() => cached_query_vector(emb.clone(), &normalized_text).await,
            _ => None,
        };

        Ok(HydratedQuery {
            raw_query: req.raw_query.clone(),
            normalized_text,
            expanded_terms,
            extracted_codes,
            query_vector,
            inferred_nsfw_intent,
            user_category_affinity,
            forced_peer_username,
            forced_peer_id,
            adult_affinity,
        })
    }
}

#[cfg(test)]
mod query_vector_tests {
    use super::cached_query_vector;
    use std::sync::Arc;
    use async_trait::async_trait;
    use sousou_core::{Embedder, Result};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    struct Slow {
        delay: Duration,
        calls: AtomicUsize,
    }

    #[async_trait]
    impl Embedder for Slow {
        fn dimension(&self) -> usize {
            4
        }
        async fn embed_query(&self, _text: &str) -> Result<Vec<f32>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(self.delay).await;
            Ok(vec![0.5; 4])
        }
        async fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
            Ok(texts.iter().map(|_| vec![0.5; 4]).collect())
        }
    }

    #[tokio::test]
    async fn repeated_queries_hit_the_cache_and_a_stalled_api_does_not_stall_search() {
        let fast = Arc::new(Slow { delay: Duration::from_millis(1), calls: AtomicUsize::new(0) });
        assert!(cached_query_vector(fast.clone(), "缓存测试 一").await.is_some());
        assert!(cached_query_vector(fast.clone(), "缓存测试 一").await.is_some());
        assert_eq!(fast.calls.load(Ordering::SeqCst), 1, "second search served from cache");

        let stalled = Arc::new(Slow { delay: Duration::from_secs(30), calls: AtomicUsize::new(0) });
        let started = std::time::Instant::now();
        assert!(cached_query_vector(stalled, "超时测试 二").await.is_none(), "falls back to lexical-only");
        assert!(started.elapsed() < Duration::from_secs(3));

        // A slow-but-finishing call fills the cache for the next search.
        let slowish = Arc::new(Slow { delay: Duration::from_millis(1800), calls: AtomicUsize::new(0) });
        assert!(cached_query_vector(slowish.clone(), "迟到测试 三").await.is_none(), "too slow this time");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(cached_query_vector(slowish.clone(), "迟到测试 三").await.is_some(), "cached when it arrived");
        assert_eq!(slowish.calls.load(Ordering::SeqCst), 1);
    }

    /// 回归：正在飞行的 key 若随运行时一起被取消（测试 runtime 销毁 / 任务 abort），
    /// 不能永久留在 inflight 里 —— 否则此后同文本查询每次都等满 1.5s 超时、拿不到向量。
    #[test]
    fn cancelled_inflight_query_is_released_and_a_later_call_re_embeds() {
        let stalled = Arc::new(Slow { delay: Duration::from_secs(30), calls: AtomicUsize::new(0) });
        // 起一个独立运行时，让后台嵌入任务随它一起被销毁（模拟另一条测试结束）。
        let stalled_for_rt = stalled.clone();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            // 超时返回 None；此时后台任务仍在跑（key 在 inflight 里）。
            assert!(cached_query_vector(stalled_for_rt, "取消测试 四").await.is_none());
        });
        // runtime 被销毁 → spawn 的任务被取消 → Drop guard 必须清掉 inflight key。
        drop(rt);
        // 新运行时里再查同文本：必须重新发起嵌入，而不是被永久 inflight 卡住到超时。
        let fast = Arc::new(Slow { delay: Duration::from_millis(1), calls: AtomicUsize::new(0) });
        let rt2 = tokio::runtime::Runtime::new().unwrap();
        rt2.block_on(async {
            let started = std::time::Instant::now();
            assert!(cached_query_vector(fast.clone(), "取消测试 四").await.is_some());
            assert!(
                started.elapsed() < Duration::from_millis(500),
                "no 1.5s stall: inflight key was released"
            );
            assert_eq!(fast.calls.load(Ordering::SeqCst), 1);
        });
    }
}
