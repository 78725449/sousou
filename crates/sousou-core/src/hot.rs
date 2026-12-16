//! 热搜榜的共享排序规则。
//!
//! 数据源是 `search_logs` 按时间窗聚合出的自然热度；后台可通过
//! `hot_keyword_meta.sort` 做人工排序，人工排序优先于自然热度。
//! 管理后台、Bot 热搜页、MiniApp 热搜页必须全部调用本模块，禁止各自排序。

use std::collections::{HashMap, HashSet};

use crate::models::HotKeywordMeta;

/// 合并自然热搜与运营覆盖，返回最终展示顺序。
///
/// - `rows`：时间窗内的自然热搜 `(keyword, count)`。
/// - `meta`：`hot_keyword_meta` 全量（含停用词与零热度人工词）。
/// - `include_disabled`：管理后台传 `true` 以保留停用词；公开端传 `false`。
///
/// 顺序：`sort > 0` 的行按 `sort ASC` 在最前；其余按 `count DESC, keyword ASC`。
pub fn merge_hot_keywords(
    rows: Vec<(String, i64)>,
    meta: &[HotKeywordMeta],
    include_disabled: bool,
) -> Vec<(String, i64)> {
    let meta_map: HashMap<String, &HotKeywordMeta> =
        meta.iter().map(|m| (m.keyword.to_lowercase(), m)).collect();
    let mut merged: Vec<(String, i64)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for (kw, count) in rows {
        let lower = kw.to_lowercase();
        if !include_disabled && meta_map.get(&lower).map(|m| !m.enabled).unwrap_or(false) {
            continue;
        }
        if seen.insert(lower) {
            merged.push((kw, count));
        }
    }
    for m in meta {
        if !include_disabled && !m.enabled {
            continue;
        }
        let lower = m.keyword.to_lowercase();
        if seen.insert(lower) {
            merged.push((m.keyword.clone(), 0));
        }
    }

    merged.sort_by(|a, b| {
        let ma = meta_map.get(&a.0.to_lowercase());
        let mb = meta_map.get(&b.0.to_lowercase());
        let sa = ma.map(|m| if m.sort > 0 { m.sort as i64 } else { i64::MAX }).unwrap_or(i64::MAX);
        let sb = mb.map(|m| if m.sort > 0 { m.sort as i64 } else { i64::MAX }).unwrap_or(i64::MAX);
        sa.cmp(&sb)
            .then(b.1.cmp(&a.1))
            .then(a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(keyword: &str, enabled: bool, sort: i32) -> HotKeywordMeta {
        HotKeywordMeta { keyword: keyword.to_string(), category_id: None, enabled, sort }
    }

    #[test]
    fn natural_heat_is_default_order() {
        let rows = vec![("a".to_string(), 1), ("b".to_string(), 9), ("c".to_string(), 5)];
        let out = merge_hot_keywords(rows, &[], false);
        assert_eq!(out.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), vec!["b", "c", "a"]);
    }

    #[test]
    fn manual_sort_wins_and_disabled_is_hidden_publicly() {
        let rows = vec![("a".to_string(), 100), ("b".to_string(), 1), ("c".to_string(), 50)];
        let meta = vec![meta("a", true, 20), meta("b", true, 10), meta("c", false, 0)];
        let public = merge_hot_keywords(rows.clone(), &meta, false);
        assert_eq!(public.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), vec!["b", "a"]);
        let admin = merge_hot_keywords(rows, &meta, true);
        assert_eq!(admin.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), vec!["b", "a", "c"]);
    }
}
