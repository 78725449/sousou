//! `bots` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl BotsStore for MemoryStorage {
    async fn upsert_bot_instance(&self, instance: &BotInstance) -> Result<BotInstance> {
        let mut rows = self.bot_instances.write();
        let now = Utc::now();
        if let Some(existing) = rows.iter_mut().find(|r| r.bot_username == instance.bot_username) {
            let created_at = existing.created_at;
            let total_queries = existing.total_queries;
            let mut next = instance.clone();
            next.created_at = created_at;
            next.total_queries = total_queries;
            next.updated_at = now;
            *existing = next.clone();
            return Ok(next);
        }
        let mut next = instance.clone();
        if next.created_at.timestamp() == 0 {
            next.created_at = now;
        }
        next.updated_at = now;
        rows.push(next.clone());
        Ok(next)
    }

    async fn get_bot_instance(&self, bot_username: &str) -> Result<Option<BotInstance>> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        Ok(self
            .bot_instances
            .read()
            .iter()
            .find(|r| r.bot_username.to_ascii_lowercase() == key)
            .cloned())
    }

    async fn get_bot_instance_by_bot_id(&self, bot_id: i64) -> Result<Option<BotInstance>> {
        Ok(self
            .bot_instances
            .read()
            .iter()
            .find(|r| r.bot_id == Some(bot_id))
            .cloned())
    }

    async fn list_bot_instances(&self) -> Result<Vec<BotInstance>> {
        let mut rows = self.bot_instances.read().clone();
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.bot_username.cmp(&b.bot_username)));
        Ok(rows)
    }

    async fn delete_bot_instance(&self, bot_username: &str) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let mut rows = self.bot_instances.write();
        let before = rows.len();
        rows.retain(|r| r.bot_username.to_ascii_lowercase() != key);
        // 0066：实例没了，它的 `bot_menu_bindings` 行也一起清（PG 侧同语义）。
        let deleted = rows.len() != before;
        drop(rows);
        self.bot_menu_bindings.write().remove(&key);
        Ok(deleted)
    }

    async fn set_bot_instance_active(&self, bot_username: &str, active: bool) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let mut rows = self.bot_instances.write();
        let Some(row) = rows.iter_mut().find(|r| r.bot_username.to_ascii_lowercase() == key) else {
            return Ok(false);
        };
        row.is_active = active;
        row.updated_at = Utc::now();
        Ok(true)
    }

    async fn set_bot_instance_profile_state(
        &self,
        bot_username: &str,
        aligned: bool,
        drift: &[String],
        revenue_enabled: bool,
    ) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let mut rows = self.bot_instances.write();
        let Some(row) = rows.iter_mut().find(|r| r.bot_username.to_ascii_lowercase() == key) else {
            return Ok(false);
        };
        let now = Utc::now();
        row.profile_aligned = aligned;
        row.profile_drift = drift.to_vec();
        row.revenue_enabled = revenue_enabled;
        row.last_profile_check_at = Some(now);
        row.updated_at = now;
        Ok(true)
    }

    async fn bot_active_user_counts(&self, days: i32) -> Result<HashMap<String, i64>> {
        let since = Utc::now() - chrono::Duration::days(days.max(1) as i64);
        let mut sets: HashMap<String, HashSet<i64>> = HashMap::new();
        for task in self.search_tasks.read().iter() {
            let bot = task.bot_username.trim();
            if bot.is_empty() {
                continue;
            }
            let Some(uid) = task.tg_user_id else {
                continue;
            };
            let at = task.created_at.or(task.updated_at);
            if at.is_some_and(|t| t < since) {
                continue;
            }
            sets.entry(bot.to_ascii_lowercase()).or_default().insert(uid);
        }
        Ok(sets.into_iter().map(|(k, v)| (k, v.len() as i64)).collect())
    }

    async fn bot_last_activity_times(&self) -> Result<HashMap<String, DateTime<Utc>>> {
        let mut out: HashMap<String, DateTime<Utc>> = HashMap::new();
        for task in self.search_tasks.read().iter() {
            let bot = task.bot_username.trim();
            if bot.is_empty() {
                continue;
            }
            let Some(at) = task.created_at.or(task.updated_at) else {
                continue;
            };
            let key = bot.to_ascii_lowercase();
            let replace = out.get(&key).is_none_or(|cur| at > *cur);
            if replace {
                out.insert(key, at);
            }
        }
        Ok(out)
    }

    async fn bot_daily_growth(&self, bot_username: &str, days: i32) -> Result<Vec<BotDailyGrowth>> {
        let bot = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let days = days.clamp(1, 90);
        let today = beijing_day(Utc::now());
        let mut out: Vec<BotDailyGrowth> = (0..days)
            .rev()
            .map(|i| BotDailyGrowth {
                day: (today - chrono::Duration::days(i as i64)).format("%Y-%m-%d").to_string(),
                ..Default::default()
            })
            .collect();
        let index: HashMap<String, usize> = out
            .iter()
            .enumerate()
            .map(|(i, g)| (g.day.clone(), i))
            .collect();
        let mut users_by_day: HashMap<String, HashSet<i64>> = HashMap::new();
        for task in self.search_tasks.read().iter() {
            if task.bot_username.trim().trim_start_matches('@').to_ascii_lowercase() != bot {
                continue;
            }
            let Some(at) = task.created_at.or(task.updated_at) else { continue };
            let day = beijing_day(at).format("%Y-%m-%d").to_string();
            let Some(&i) = index.get(&day) else { continue };
            out[i].search_tasks += 1;
            if let Some(uid) = task.tg_user_id {
                users_by_day.entry(day).or_default().insert(uid);
            }
        }
        for (day, users) in users_by_day {
            if let Some(&i) = index.get(&day) {
                out[i].active_users = users.len() as i64;
            }
        }
        for event in self.traffic_events.read().iter() {
            if event.bot_username.trim().trim_start_matches('@').to_ascii_lowercase() != bot {
                continue;
            }
            let Some(at) = event.occurred_at.or(event.received_at) else { continue };
            let day = beijing_day(at).format("%Y-%m-%d").to_string();
            let Some(&i) = index.get(&day) else { continue };
            match event.event_type.as_str() {
                // 每日增长只展示原始事件计数，不计算 CTR；点击类事件合并展示为 click + ad_click。
                TRAFFIC_EVENT_IMPRESSION => out[i].impressions += 1,
                TRAFFIC_EVENT_CLICK | TRAFFIC_EVENT_AD_CLICK => out[i].clicks += 1,
                _ => {}
            }
        }
        Ok(out)
    }

    async fn list_digest_subscribers(&self) -> Result<Vec<i64>> {
        let mut out: Vec<i64> = self
            .user_preferences
            .iter()
            .filter(|p| p.value().digest_subscribed)
            .map(|p| *p.key())
            .collect();
        out.sort_unstable();
        Ok(out)
    }

    async fn list_recent_search_tasks(&self, limit: usize) -> Result<Vec<SearchTask>> {
        let mut rows: Vec<SearchTask> = self.search_tasks.read().iter().cloned().collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.clamp(1, 100_000));
        Ok(rows)
    }

    async fn list_traffic_events_since(&self, since: DateTime<Utc>, limit: usize) -> Result<Vec<TrafficEvent>> {
        let mut rows: Vec<TrafficEvent> = self
            .traffic_events
            .read()
            .iter()
            .filter(|e| e.occurred_at.or(e.received_at).is_some_and(|t| t >= since))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows.truncate(limit.clamp(1, 100_000));
        Ok(rows)
    }

    async fn touch_bot_instance_last_seen(&self, bot_username: &str) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let mut rows = self.bot_instances.write();
        let Some(row) = rows.iter_mut().find(|r| r.bot_username.to_ascii_lowercase() == key) else {
            return Ok(false);
        };
        row.last_seen_at = Some(Utc::now());
        Ok(true)
    }

}
