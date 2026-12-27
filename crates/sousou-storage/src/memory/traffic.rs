//! `traffic` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl TrafficStore for MemoryStorage {
    async fn keyword_traffic_snapshot(
        &self,
        keyword: &str,
        capacity: i32,
        now: DateTime<Utc>,
    ) -> Result<KeywordTrafficSnapshot> {
        let keyword_norm = normalize_keyword(keyword);
        if keyword_norm.is_empty() {
            return Ok(KeywordTrafficSnapshot::empty(keyword_norm, capacity, now));
        }
        let (y0, y1) = HotWindow::Yesterday.range(now);
        let (d0, d1) = (y0 - Duration::days(1), y0);
        let (w0, w1) = HotWindow::SevenDays.range(now);
        let (pw0, pw1) = pricing_week_window(now);
        let since_30d = now - Duration::days(30);

        let logs = self.search_logs.read();
        let mut yesterday_searches = 0i64;
        let mut day_before_searches = 0i64;
        let mut seven_day_searches = 0i64;
        let mut searchers = HashSet::new();
        let mut pricing_week_searches = 0i64;
        let mut pricing_searchers = HashSet::new();
        for log in logs.iter() {
            if log.query_norm != keyword_norm {
                continue;
            }
            if log.at >= y0 && log.at < y1 {
                yesterday_searches += 1;
            }
            if log.at >= d0 && log.at < d1 {
                day_before_searches += 1;
            }
            if log.at >= w0 && log.at < w1 {
                seven_day_searches += 1;
                if let Some(uid) = log.tg_user_id {
                    searchers.insert(uid);
                }
            }
            if log.at >= pw0 && log.at < pw1 {
                pricing_week_searches += 1;
                if let Some(uid) = log.tg_user_id {
                    pricing_searchers.insert(uid);
                }
            }
        }

        let mut ad_impressions_yesterday = 0i64;
        let mut ad_clicks_yesterday = 0i64;
        let mut related_impressions_yesterday = 0i64;
        let mut related_impressions_day_before = 0i64;
        for event in self.traffic_events.read().iter() {
            if event.placement.trim().is_empty() || event.matched_keyword_norm != keyword_norm {
                continue;
            }
            let at = event.occurred_at.unwrap_or_else(Utc::now);
            let in_yesterday = at >= y0 && at < y1;
            let in_day_before = at >= d0 && at < d1;
            if in_yesterday {
                match event.event_type.as_str() {
                    TRAFFIC_EVENT_IMPRESSION => ad_impressions_yesterday += 1,
                    TRAFFIC_EVENT_AD_CLICK => ad_clicks_yesterday += 1,
                    _ => {}
                }
            }
            if event.event_type == TRAFFIC_EVENT_IMPRESSION
                && !event.query_norm.is_empty()
                && event.query_norm != event.matched_keyword_norm
            {
                if in_yesterday {
                    related_impressions_yesterday += 1;
                } else if in_day_before {
                    related_impressions_day_before += 1;
                }
            }
        }

        let orders = self.ad_orders.read();
        let mut occupied: HashSet<i32> = HashSet::new();
        let mut paid_orders_30d = 0i64;
        let mut last_paid: Option<(DateTime<Utc>, i64)> = None;
        for order in orders.iter() {
            if order.kind != AD_KIND_KEYWORD_RANK
                || normalize_keyword(&order.keyword) != keyword_norm
            {
                continue;
            }
            let live = order.status == AD_ORDER_PENDING_REVIEW
                || (order.status == AD_ORDER_ACTIVE && order.ends_at.is_some_and(|e| e > now));
            if live {
                if let Some(rank) = order.rank_position {
                    occupied.insert(rank);
                }
            }
            let paid = matches!(
                order.status.as_str(),
                AD_ORDER_PENDING_REVIEW | AD_ORDER_ACTIVE | AD_ORDER_COMPLETED
            );
            if paid {
                if order.created_at.is_some_and(|at| at >= since_30d) {
                    paid_orders_30d += 1;
                }
                let at = order.created_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
                if last_paid.map(|(prev, _)| at > prev).unwrap_or(true) {
                    last_paid = Some((at, order.price_cents));
                }
            }
        }
        let prefix = format!("keyword_rank:{keyword_norm}:");
        let reminder_count = self
            .ad_inventory_reminders
            .iter()
            .filter(|entry| entry.key().1.starts_with(&prefix))
            .count() as i64;

        let occupied_ranks = occupied.len();
        let open_ranks = (capacity.max(0) as usize).saturating_sub(occupied_ranks);
        Ok(KeywordTrafficSnapshot {
            keyword_norm,
            computed_at: now,
            yesterday_searches,
            day_before_searches,
            seven_day_searches,
            seven_day_unique_searchers: searchers.len() as i64,
            pricing_week_start: pw0,
            pricing_week_end: pw1,
            pricing_week_searches,
            pricing_week_unique_searchers: pricing_searchers.len() as i64,
            related_impressions_yesterday,
            related_impressions_day_before,
            occupied_ranks,
            open_ranks,
            reminder_count,
            paid_orders_30d,
            last_paid_price_cents: last_paid.map(|(_, price)| price),
            ad_impressions_yesterday,
            ad_clicks_yesterday,
        })
    }

    async fn record_traffic_events(&self, events: &[TrafficEvent]) -> Result<()> {
        let now = Utc::now();
        let mut touched_tasks: Vec<i64> = Vec::new();
        {
            let mut rows = self.traffic_events.write();
            for event in events {
                if let Some(key) = event
                    .dedupe_key
                    .as_deref()
                    .map(str::trim)
                    .filter(|key| !key.is_empty())
                {
                    if rows.iter().any(|row| row.dedupe_key.as_deref() == Some(key)) {
                        continue;
                    }
                }
                let mut row = event.clone();
                if row.id <= 0 {
                    row.id = self.next_id.fetch_add(1, Ordering::Relaxed);
                }
                if row.occurred_at.is_none() {
                    row.occurred_at = Some(now);
                }
                if row.received_at.is_none() {
                    row.received_at = Some(now);
                }
                if row.attribution_level.trim().is_empty() {
                    row.attribution_level = AttributionLevel::Unknown.as_str().to_string();
                }
                if row.search_task_id.is_some() && row.surface == "search_callback" {
                    if let Some(task_id) = row.search_task_id {
                        touched_tasks.push(task_id);
                    }
                }
                rows.push(row);
            }
        }
        if !touched_tasks.is_empty() {
            let mut tasks = self.search_tasks.write();
            for task_id in touched_tasks {
                if let Some(task) = tasks.iter_mut().find(|t| t.id == task_id) {
                    task.revision += 1;
                    task.interaction_count += 1;
                    task.last_interaction_at = Some(now);
                    task.updated_at = Some(now);
                }
            }
        }
        Ok(())
    }

    async fn list_traffic_events(
        &self,
        task_id: Option<i64>,
        order_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>> {
        let mut rows: Vec<TrafficEvent> = self
            .traffic_events
            .read()
            .iter()
            .filter(|e| task_id.is_none_or(|id| e.search_task_id == Some(id)))
            .filter(|e| order_id.is_none_or(|id| e.order_id == Some(id)))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows.truncate(limit.clamp(1, 5000));
        Ok(rows)
    }

    async fn create_traffic_tokens(&self, tokens: &[TrafficToken]) -> Result<()> {
        let mut rows = self.traffic_tokens.write();
        let now = Utc::now();
        for token in tokens {
            let mut row = token.clone();
            if row.created_at.is_none() {
                row.created_at = Some(now);
            }
            rows.insert(row.token.clone(), row);
        }
        Ok(())
    }

    async fn get_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>> {
        Ok(self.traffic_tokens.read().get(token.trim()).cloned())
    }

    async fn consume_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>> {
        let now = Utc::now();
        let mut rows = self.traffic_tokens.write();
        let Some(row) = rows.get_mut(token.trim()) else {
            return Ok(None);
        };
        if !row.is_usable(now) {
            return Ok(None);
        }
        if row.single_use {
            row.used_at = Some(now);
        }
        Ok(Some(row.clone()))
    }

    async fn find_traffic_token_by_target(
        &self,
        purpose: &str,
        target_ref: &str,
    ) -> Result<Option<TrafficToken>> {
        let now = Utc::now();
        Ok(self
            .traffic_tokens
            .read()
            .values()
            .filter(|t| t.purpose == purpose && t.target_ref == target_ref && t.is_usable(now))
            .max_by(|a, b| a.created_at.cmp(&b.created_at))
            .cloned())
    }

}
