//! Stage 4 可见性过滤：`FilterPolicy`（可见性 / 安全门禁 / 分类分面 / 垂类过滤）。

use sousou_core::*;
use std::collections::HashMap;

use super::FeatureBundle;

/// `VisibilityPolicy::evaluate` 里 `safety_gate` 的判定口径（同一份规则，
/// 见 `sousou_core::index_contract::VisibilityPolicy::evaluate`）；这里抽出来
/// 只为了在 FilterPolicy 里能提前短路，避免为必然被 Hide 的候选做文本归一化。
fn is_safety_gate_reason(gate_reason: &str) -> bool {
    let gate = gate_reason.trim().to_ascii_lowercase();
    gate.starts_with("safety_redline") || gate.starts_with("csam")
}

/// FilterPolicy：可见性、安全模式、分类/分支/类型与垂类过滤。
pub struct FilterPolicy;

impl FilterPolicy {
    pub fn filter(
        req: &SearchRequest,
        hydrated: &HydratedQuery,
        features: &FeatureBundle,
        merged: HashMap<String, RecalledCandidate>,
    ) -> (Vec<RecalledCandidate>, usize) {
        let mut visible_candidates = Vec::with_capacity(merged.len());
        let mut safe_ios_filtered_count = 0usize;
        for (_, cand) in merged {
            let doc = &cand.document;
            let peer = features.peers.get(&doc.peer_id);
            // P-8 前置快路径：`minor_age_signal` 只有在「本来会放行」的候选上才影响判决
            // （`VisibilityPolicy::evaluate_flags` 里 hidden / blacklisted /
            // not_indexed / safety_gate 都无条件 Hide，`minor_age_signal` 不改变结论）。
            // 先把这些候选跳过，省掉每次 3 次堆分配（`format!` + `to_lowercase` +
            // `collect`）的文本归一化；未被跳过的候选仍走完整判定与计数口径。
            if features.hidden_docs.contains(&doc.doc_id)
                || features.blacklisted.contains(&doc.peer_id)
                || peer.map(|p| !p.is_indexed()).unwrap_or(false)
                || is_safety_gate_reason(&doc.gate_reason)
            {
                continue;
            }
            let age_text = format!("{} {}", doc.title, doc.body);
            let compact: String = age_text
                .to_lowercase()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let minor_age_signal =
                crate::video_vertical::explicit_minor_age(&compact).is_some()
                    || crate::video_vertical::SafetySentinel::needs_age_review(&age_text).is_some();
            let decision = VisibilityPolicy::evaluate(&VisibilityInput {
                surface: "search",
                doc,
                peer,
                hidden_doc: features.hidden_docs.contains(&doc.doc_id),
                blacklisted: features.blacklisted.contains(&doc.peer_id),
                bot_profile: req.bot_profile,
                minor_filter: req.minor_filter,
                minor_age_signal,
            });
            if matches!(decision.action, VisibilityAction::Hide | VisibilityAction::AgeGate) {
                if decision.reason_codes.iter().any(|r| r == "safe_ios_adult") {
                    safe_ios_filtered_count += 1;
                }
                continue;
            }
            if let Some(forced_uname) = &hydrated.forced_peer_username {
                let matches_uname = doc
                    .peer_username
                    .as_ref()
                    .map(|u| u.eq_ignore_ascii_case(forced_uname))
                    .unwrap_or(false);
                if !matches_uname {
                    continue;
                }
            }
            if let Some(cat) = req.category_filter {
                if doc.doc_kind != cat {
                    continue;
                }
            }
            if let Some(branch) = req.branch() {
                if doc.doc_kind.branch() != branch {
                    continue;
                }
            }
            if let Some(kind) = req.kind_filter() {
                if doc.doc_kind != kind {
                    continue;
                }
            }
            if let Some(code) = req.facet_code("video") {
                if !crate::vertical::current().matches_filter(doc, code) {
                    continue;
                }
            }
            visible_candidates.push(cand);
        }
        (visible_candidates, safe_ios_filtered_count)
    }
}
