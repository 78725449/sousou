//! Stage 3 特征水合：`FeatureBundle` / `FeatureProvider` / `FeatureHydrator` 端口。

use async_trait::async_trait;
use sousou_core::*;
use std::collections::{HashMap, HashSet};

/// FeatureBundle：候选与主体特征水合结果（主体档案、黑名单、单条隐藏集合）。
#[derive(Default)]
pub struct FeatureBundle {
    pub peers: HashMap<i64, TgPeer>,
    pub blacklisted: HashSet<i64>,
    pub hidden_docs: HashSet<String>,
    pub seen_doc_ids: HashSet<String>,
    pub seen_peer_ids: HashSet<i64>,
}

/// FeatureProvider：成批读取主体与可见性特征；读失败 fail-open 为空特征。
pub struct FeatureProvider;

impl FeatureProvider {
    pub async fn hydrate(
        storage: &dyn StorageRepository,
        merged: &HashMap<String, RecalledCandidate>,
        tg_user_id: Option<i64>,
    ) -> FeatureBundle {
        let peer_ids: Vec<i64> = merged
            .values()
            .map(|c| c.document.peer_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let peers = storage.get_peers_batch(&peer_ids).await.unwrap_or_default();
        let mut peer_keys: Vec<(i64, Option<String>)> = Vec::new();
        let mut seen_peers = HashSet::new();
        for cand in merged.values() {
            if seen_peers.insert(cand.document.peer_id) {
                peer_keys.push((cand.document.peer_id, cand.document.peer_username.clone()));
            }
        }
        let blacklisted = storage.blacklisted_peers(&peer_keys).await.unwrap_or_default();
        let candidate_doc_ids: Vec<String> = merged.keys().cloned().collect();
        let hidden_docs = storage
            .hidden_document_ids(&candidate_doc_ids)
            .await
            .unwrap_or_default();
        let seen = match tg_user_id {
            Some(uid) => sousou_core::load_user_seen_state(storage, uid, 30).await,
            None => sousou_core::UserSeenState::default(),
        };
        FeatureBundle {
            peers,
            blacklisted,
            hidden_docs,
            seen_doc_ids: seen.seen_doc_ids.into_iter().collect(),
            seen_peer_ids: seen.seen_peer_ids.into_iter().collect(),
        }
    }
}

/// B13：特征水合端口。默认实现就是现有 `FeatureProvider::hydrate`；测试/部署可注入替代实现。
#[async_trait]
pub trait FeatureHydrator: Send + Sync {
    async fn hydrate(
        &self,
        storage: &dyn StorageRepository,
        merged: &HashMap<String, RecalledCandidate>,
        tg_user_id: Option<i64>,
    ) -> FeatureBundle;
}

pub struct DefaultFeatureHydrator;

#[async_trait]
impl FeatureHydrator for DefaultFeatureHydrator {
    async fn hydrate(
        &self,
        storage: &dyn StorageRepository,
        merged: &HashMap<String, RecalledCandidate>,
        tg_user_id: Option<i64>,
    ) -> FeatureBundle {
        FeatureProvider::hydrate(storage, merged, tg_user_id).await
    }
}
