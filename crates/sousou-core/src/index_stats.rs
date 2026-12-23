//! RI-05：主体级索引统计与 DB↔索引对账契约。
//!
//! DB 仍是事实源；这里只定义只读统计与对账结果，不参与审核、展示或排序决策。
//! 索引侧统计只读倒排词典 / fast field；每个主体最多回读一条 stored 文档取最新 message_id。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// 词法索引按主体聚合的可检索覆盖。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerIndexStats {
    pub peer_id: i64,
    /// 当前可检索文档数（`is_indexed=1`，含主体卡片）。
    pub indexed_docs: u64,
    /// 最新非卡片内容的发布时间；没有非卡片内容时为空。
    #[serde(default)]
    pub latest_post_at: Option<DateTime<Utc>>,
    /// 最新非卡片内容的 Telegram message_id（供核对；同一秒并列不参与漂移判定）。
    #[serde(default)]
    pub latest_message_id: Option<i64>,
}

/// DB 事实源按主体聚合的文档覆盖（只读）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerDocumentStats {
    /// `indexed_documents.status = indexed` 的行数（含主体卡片）。
    pub indexed_docs: u64,
    /// DB 保留但隐藏的行数。
    pub hidden_docs: u64,
    /// 最新非卡片内容的发布时间（仅 status=indexed）。
    #[serde(default)]
    pub latest_post_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub latest_message_id: Option<i64>,
}

/// 单主体对账结论；计数差异优先于最新消息时间差异。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexReconcileStatus {
    Ok,
    MissingInIndex,
    ExtraInIndex,
    LatestMismatch,
}

/// 单主体对账项：DB 事实 vs 索引覆盖。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerIndexReconcile {
    pub peer_id: i64,
    pub db_indexed_docs: u64,
    pub db_hidden_docs: u64,
    pub index_indexed_docs: u64,
    /// 索引可检索条数 - DB 可索引条数；负 = 索引少了，正 = 索引多了。
    pub index_delta: i64,
    pub status: IndexReconcileStatus,
    #[serde(default)]
    pub db_latest_post_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub index_latest_post_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub db_latest_message_id: Option<i64>,
    #[serde(default)]
    pub index_latest_message_id: Option<i64>,
}

/// 一次只读对账报告（按 peer_id 升序，不修改 DB 或索引）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexReconcileReport {
    pub index_name: String,
    pub doc_mapping_version: u32,
    pub generated_at: DateTime<Utc>,
    pub db_peers: usize,
    pub index_peers: usize,
    pub db_indexed_docs: u64,
    pub index_indexed_docs: u64,
    /// 索引可检索总数 - DB 可索引总数。
    pub index_delta: i64,
    pub drift_peers: usize,
    pub items: Vec<PeerIndexReconcile>,
}

/// 分片合并：文档数相加；最新内容按完整发布时间、message_id 取优。
pub fn merge_peer_index_stats(
    into: &mut BTreeMap<i64, PeerIndexStats>,
    incoming: PeerIndexStats,
) {
    let entry = into.entry(incoming.peer_id).or_insert_with(|| PeerIndexStats {
        peer_id: incoming.peer_id,
        ..Default::default()
    });
    entry.indexed_docs = entry.indexed_docs.saturating_add(incoming.indexed_docs);
    let replace_latest = match (entry.latest_post_at, incoming.latest_post_at) {
        (None, Some(_)) => true,
        (Some(a), Some(b)) => {
            b.timestamp() > a.timestamp()
                || (b.timestamp() == a.timestamp()
                    && incoming.latest_message_id.unwrap_or(i64::MIN)
                        > entry.latest_message_id.unwrap_or(i64::MIN))
        }
        _ => false,
    };
    if replace_latest {
        entry.latest_post_at = incoming.latest_post_at;
        entry.latest_message_id = incoming.latest_message_id;
    }
}

fn latest_post_mismatch(db: &PeerDocumentStats, index: &PeerIndexStats) -> bool {
    match (db.latest_post_at, index.latest_post_at) {
        (None, None) => false,
        // fast field posted_at 是秒级；同一秒多条消息不判漂移，message_id 仅作展示核对。
        (Some(db_at), Some(index_at)) => db_at.timestamp() != index_at.timestamp(),
        _ => db.indexed_docs > 0 || index.indexed_docs > 0,
    }
}

/// 纯函数对账：不访问存储；`peer_ids=None` 时由调用方传入全量结果。
pub fn build_index_reconcile_report(
    index_name: impl Into<String>,
    doc_mapping_version: u32,
    db_stats: &HashMap<i64, PeerDocumentStats>,
    index_stats: &[PeerIndexStats],
    generated_at: DateTime<Utc>,
) -> IndexReconcileReport {
    let index_by_peer: HashMap<i64, &PeerIndexStats> =
        index_stats.iter().map(|s| (s.peer_id, s)).collect();
    let peers: BTreeSet<i64> = db_stats
        .keys()
        .copied()
        .chain(index_by_peer.keys().copied())
        .collect();
    let mut items = Vec::with_capacity(peers.len());
    let mut db_indexed_docs = 0u64;
    let mut index_indexed_docs = 0u64;
    let mut drift_peers = 0usize;

    for peer_id in peers {
        let db = db_stats.get(&peer_id).cloned().unwrap_or_default();
        let index = index_by_peer
            .get(&peer_id)
            .copied()
            .cloned()
            .unwrap_or_else(|| PeerIndexStats {
                peer_id,
                ..Default::default()
            });
        let index_delta = index.indexed_docs as i64 - db.indexed_docs as i64;
        let status = if index_delta < 0 {
            IndexReconcileStatus::MissingInIndex
        } else if index_delta > 0 {
            IndexReconcileStatus::ExtraInIndex
        } else if latest_post_mismatch(&db, &index) {
            IndexReconcileStatus::LatestMismatch
        } else {
            IndexReconcileStatus::Ok
        };
        db_indexed_docs += db.indexed_docs;
        index_indexed_docs += index.indexed_docs;
        if status != IndexReconcileStatus::Ok {
            drift_peers += 1;
        }
        items.push(PeerIndexReconcile {
            peer_id,
            db_indexed_docs: db.indexed_docs,
            db_hidden_docs: db.hidden_docs,
            index_indexed_docs: index.indexed_docs,
            index_delta,
            status,
            db_latest_post_at: db.latest_post_at,
            index_latest_post_at: index.latest_post_at,
            db_latest_message_id: db.latest_message_id,
            index_latest_message_id: index.latest_message_id,
        });
    }

    IndexReconcileReport {
        index_name: index_name.into(),
        doc_mapping_version,
        generated_at,
        db_peers: db_stats.len(),
        index_peers: index_stats.iter().filter(|s| s.indexed_docs > 0).count(),
        db_indexed_docs,
        index_indexed_docs,
        index_delta: index_indexed_docs as i64 - db_indexed_docs as i64,
        drift_peers,
        items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(secs, 0).expect("timestamp")
    }

    #[test]
    fn reconcile_classifies_count_and_latest_drift() {
        let now = at(1_000);
        let mut db = HashMap::new();
        db.insert(
            1,
            PeerDocumentStats {
                indexed_docs: 2,
                hidden_docs: 0,
                latest_post_at: Some(at(100)),
                latest_message_id: Some(10),
            },
        );
        db.insert(
            2,
            PeerDocumentStats {
                indexed_docs: 2,
                hidden_docs: 0,
                latest_post_at: Some(at(200)),
                latest_message_id: Some(20),
            },
        );
        db.insert(
            3,
            PeerDocumentStats {
                indexed_docs: 1,
                hidden_docs: 0,
                latest_post_at: Some(at(300)),
                latest_message_id: Some(30),
            },
        );
        db.insert(
            4,
            PeerDocumentStats {
                indexed_docs: 1,
                hidden_docs: 0,
                latest_post_at: Some(at(400)),
                latest_message_id: Some(40),
            },
        );
        db.insert(
            5,
            PeerDocumentStats {
                indexed_docs: 0,
                hidden_docs: 3,
                latest_post_at: None,
                latest_message_id: None,
            },
        );
        let index = vec![
            PeerIndexStats {
                peer_id: 1,
                indexed_docs: 2,
                latest_post_at: Some(at(100)),
                latest_message_id: Some(9), // 同一秒并列：不判漂移
            },
            PeerIndexStats {
                peer_id: 2,
                indexed_docs: 1,
                latest_post_at: Some(at(200)),
                latest_message_id: Some(20),
            },
            PeerIndexStats {
                peer_id: 3,
                indexed_docs: 2,
                latest_post_at: Some(at(300)),
                latest_message_id: Some(30),
            },
            PeerIndexStats {
                peer_id: 4,
                indexed_docs: 1,
                latest_post_at: Some(at(401)),
                latest_message_id: Some(40),
            },
            PeerIndexStats {
                peer_id: 6,
                indexed_docs: 1,
                latest_post_at: Some(at(600)),
                latest_message_id: Some(60),
            },
        ];
        let report = build_index_reconcile_report("sousou_lexical", 5, &db, &index, now);
        assert_eq!(report.db_peers, 5);
        assert_eq!(report.index_peers, 5);
        assert_eq!(report.db_indexed_docs, 6);
        assert_eq!(report.index_indexed_docs, 7);
        assert_eq!(report.index_delta, 1);
        assert_eq!(report.drift_peers, 4);
        let status: HashMap<i64, IndexReconcileStatus> =
            report.items.iter().map(|i| (i.peer_id, i.status)).collect();
        assert_eq!(status[&1], IndexReconcileStatus::Ok);
        assert_eq!(status[&2], IndexReconcileStatus::MissingInIndex);
        assert_eq!(status[&3], IndexReconcileStatus::ExtraInIndex);
        assert_eq!(status[&4], IndexReconcileStatus::LatestMismatch);
        assert_eq!(status[&5], IndexReconcileStatus::Ok);
        assert_eq!(status[&6], IndexReconcileStatus::ExtraInIndex);
        let item5 = report.items.iter().find(|i| i.peer_id == 5).unwrap();
        assert_eq!(item5.db_hidden_docs, 3);
        assert_eq!(item5.index_delta, 0);
    }

    #[test]
    fn merge_shards_sums_counts_and_picks_latest_post() {
        let mut merged = BTreeMap::new();
        merge_peer_index_stats(
            &mut merged,
            PeerIndexStats {
                peer_id: 7,
                indexed_docs: 2,
                latest_post_at: Some(at(100)),
                latest_message_id: Some(1),
            },
        );
        merge_peer_index_stats(
            &mut merged,
            PeerIndexStats {
                peer_id: 7,
                indexed_docs: 3,
                latest_post_at: Some(at(200)),
                latest_message_id: Some(2),
            },
        );
        let got = merged.get(&7).unwrap();
        assert_eq!(got.indexed_docs, 5);
        assert_eq!(got.latest_post_at, Some(at(200)));
        assert_eq!(got.latest_message_id, Some(2));
    }
}