//! 「发现更多」顶部智能推荐位：统一项模型、候选池与轮次选择。
//!
//! 本模块只定义容器与已有能力接入点；画像来源权重、时间窗、条数等推荐策略仍待用户定稿。
//! 当前 v0 基线只接入「今日热搜」单一明确来源，按轮次做稳定抽样，换一批只刷新顶部推荐位。

use crate::handlers::BotRuntimeContext;
use sousou_core::HotWindow;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};

/// 顶部推荐位每轮展示的候选数；策略未定前作为容器基线，不写进标准层。
pub const DISCOVER_MORE_PAGE_SIZE: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverAction {
    /// 复用现有搜索流程：由渲染层生成 /start q_<token> 深链。
    SearchKeyword(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverRecommendation {
    pub stable_key: String,
    pub source: &'static str,
    pub icon: &'static str,
    pub title: String,
    pub subtitle: Option<String>,
    pub action: DiscoverAction,
}

/// 当前已登记的候选来源。后续接入用户关键词关联结果 / 已搜索结果时，只在此扩展 provider，
/// 页面渲染与动作协议保持不变。
async fn hot_keyword_candidates(ctx: &BotRuntimeContext) -> Vec<DiscoverRecommendation> {
    let hot = crate::queries::hot_keywords(&ctx.engine, HotWindow::Today, 24)
        .await
        .keywords;
    hot.into_iter()
        .map(|row| {
            let keyword = row.keyword.trim().to_string();
            let normalized = keyword.to_lowercase();
            DiscoverRecommendation {
                stable_key: format!("hot_keyword:{normalized}"),
                source: "hot_keyword",
                icon: "🔥",
                title: keyword.clone(),
                subtitle: Some(format!("今日热搜 · {} 次", row.count)),
                action: DiscoverAction::SearchKeyword(keyword),
            }
        })
        .filter(|item| !item.title.is_empty())
        .collect()
}

fn dedupe_candidates(items: &mut Vec<DiscoverRecommendation>) {
    let mut seen = HashSet::new();
    items.retain(|item| seen.insert(item.stable_key.clone()));
}

async fn collect_candidates(ctx: &BotRuntimeContext, _uid: i64) -> Vec<DiscoverRecommendation> {
    let mut items = hot_keyword_candidates(ctx).await;
    // 预留用户画像 provider 汇总点；当前 uid 不参与权重计算（算法未定）。
    dedupe_candidates(&mut items);
    items
}

fn round_rank(uid: i64, round: usize, stable_key: &str) -> u64 {
    let mut h = DefaultHasher::new();
    uid.hash(&mut h);
    round.hash(&mut h);
    stable_key.hash(&mut h);
    h.finish()
}

/// 从候选池稳定抽取一轮：同一 (uid, round) 结果固定，换一批即 round + 1。
pub fn select_round(
    candidates: &[DiscoverRecommendation],
    uid: i64,
    round: usize,
) -> Vec<DiscoverRecommendation> {
    let mut ranked: Vec<&DiscoverRecommendation> = candidates.iter().collect();
    ranked.sort_by(|a, b| {
        round_rank(uid, round, &a.stable_key)
            .cmp(&round_rank(uid, round, &b.stable_key))
            .then_with(|| a.stable_key.cmp(&b.stable_key))
    });
    ranked
        .into_iter()
        .take(DISCOVER_MORE_PAGE_SIZE)
        .cloned()
        .collect()
}

pub async fn recommendations_round(
    ctx: &BotRuntimeContext,
    uid: i64,
    round: usize,
) -> Vec<DiscoverRecommendation> {
    let candidates = collect_candidates(ctx, uid).await;
    select_round(&candidates, uid, round)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str) -> DiscoverRecommendation {
        DiscoverRecommendation {
            stable_key: key.to_string(),
            source: "hot_keyword",
            icon: "🔥",
            title: key.to_string(),
            subtitle: None,
            action: DiscoverAction::SearchKeyword(key.to_string()),
        }
    }

    #[test]
    fn select_round_dedupes_and_respects_page_size() {
        let candidates: Vec<_> = (0..10).map(|i| item(&format!("k{i}"))).collect();
        let round0 = select_round(&candidates, 42, 0);
        assert_eq!(round0.len(), DISCOVER_MORE_PAGE_SIZE);
        let mut keys: Vec<_> = round0.iter().map(|r| r.stable_key.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), DISCOVER_MORE_PAGE_SIZE);
        let round1 = select_round(&candidates, 42, 1);
        assert_eq!(round1.len(), DISCOVER_MORE_PAGE_SIZE);
        assert_ne!(
            round0.iter().map(|r| &r.stable_key).collect::<Vec<_>>(),
            round1.iter().map(|r| &r.stable_key).collect::<Vec<_>>()
        );
    }
}
