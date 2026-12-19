/// Canonical keyword normalisation shared by search telemetry, hot keywords,
/// keyword-rank inventory and ad matching. Keep this as the single implementation:
/// trim/collapse Unicode whitespace and lowercase for case-insensitive matching.
pub fn normalize_keyword(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// 关键词报价的“当日之前一周”窗口 `[from, to)`：按北京时间自然日，
/// 取当日 00:00 之前的完整 7 个自然日，不包含当天未完成的数据。
pub fn pricing_week_window(now: chrono::DateTime<chrono::Utc>) -> (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>) {
    let (today_start, _) = crate::models::HotWindow::Today.range(now);
    (today_start - chrono::Duration::days(7), today_start)
}

/// 报价所属自然日（北京时间 YYYY-MM-DD），用于报价快照审计。
pub fn pricing_day_label(now: chrono::DateTime<chrono::Utc>) -> String {
    let offset = chrono::FixedOffset::east_opt(8 * 3600).expect("valid UTC+8 offset");
    now.with_timezone(&offset).format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keyword_trims_collapses_and_lowercases() {
        assert_eq!(normalize_keyword("  Alpha   Beta  "), "alpha beta");
        assert_eq!(normalize_keyword("南京　红姐"), "南京 红姐");
        assert_eq!(normalize_keyword("   "), "");
    }

    #[test]
    fn pricing_week_is_the_seven_complete_days_before_today() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-19T08:00:00+08:00")
            .unwrap()
            .with_timezone(&chrono::Utc);
        let (from, to) = pricing_week_window(now);
        assert_eq!(
            to.with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap()).to_rfc3339(),
            "2026-12-19T00:00:00+08:00"
        );
        assert_eq!(
            from.with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap()).to_rfc3339(),
            "2026-12-12T00:00:00+08:00"
        );
        assert_eq!(pricing_day_label(now), "2026-12-19");
    }
}
