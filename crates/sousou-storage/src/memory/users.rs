//! `users` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl UsersStore for MemoryStorage {
    async fn list_search_users(&self, limit: usize) -> Result<Vec<(i64, i64, DateTime<Utc>)>> {
        let mut users: HashMap<i64, (i64, DateTime<Utc>)> = HashMap::new();
        for log in self.search_logs.read().iter() {
            let Some(uid) = log.tg_user_id else { continue };
            let entry = users.entry(uid).or_insert((0, log.at));
            entry.0 += 1;
            if log.at > entry.1 {
                entry.1 = log.at;
            }
        }
        let mut rows: Vec<(i64, i64, DateTime<Utc>)> = users
            .into_iter()
            .map(|(uid, (count, last))| (uid, count, last))
            .collect();
        rows.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn list_user_channels(&self) -> Result<HashMap<i64, String>> {
        let epoch = DateTime::<Utc>::from_timestamp(0, 0)
            .expect("unix epoch is a valid timestamp");
        let mut latest: HashMap<i64, (DateTime<Utc>, String)> = HashMap::new();
        let consider = |uid: i64, bot: &str, at: DateTime<Utc>, out: &mut HashMap<i64, (DateTime<Utc>, String)>| {
            if uid <= 0 || bot.is_empty() {
                return;
            }
            let replace = out.get(&uid).map(|(cur, _)| at > *cur).unwrap_or(true);
            if replace {
                out.insert(uid, (at, bot.to_string()));
            }
        };
        for log in self.search_logs.read().iter() {
            if let Some(uid) = log.tg_user_id {
                consider(uid, &log.bot_username, log.at, &mut latest);
            }
        }
        for task in self.search_tasks.read().iter() {
            if let Some(uid) = task.tg_user_id {
                let at = task.created_at.or(task.updated_at).unwrap_or(epoch);
                consider(uid, &task.bot_username, at, &mut latest);
            }
        }
        for review in self.admission_reviews.read().iter() {
            if review.submitted_by > 0 && !review.source_bot_username.is_empty() {
                let at = review.updated_at.or(review.created_at).unwrap_or(epoch);
                consider(
                    review.submitted_by,
                    &review.source_bot_username,
                    at,
                    &mut latest,
                );
            }
        }
        Ok(latest
            .into_iter()
            .map(|(uid, (_, bot))| (uid, bot))
            .collect())
    }

    async fn list_user_bans(&self) -> Result<Vec<UserBan>> {
        Ok(self.user_bans.read().clone())
    }

    async fn get_user_ban(&self, tg_user_id: i64) -> Result<Option<UserBan>> {
        Ok(self
            .user_bans
            .read()
            .iter()
            .find(|b| b.tg_user_id == tg_user_id && b.active)
            .cloned())
    }

    async fn upsert_user_ban(&self, ban: &UserBan) -> Result<UserBan> {
        let now = Utc::now();
        let mut rows = self.user_bans.write();
        if let Some(existing) = rows.iter_mut().find(|b| b.tg_user_id == ban.tg_user_id) {
            let was_active = existing.active;
            existing.active = ban.active;
            existing.reason = ban.reason.clone();
            existing.banned_by = ban.banned_by.clone();
            if ban.active && !was_active {
                existing.banned_at = Some(now);
            }
            existing.updated_at = Some(now);
            return Ok(existing.clone());
        }
        let row = UserBan {
            tg_user_id: ban.tg_user_id,
            active: ban.active,
            reason: ban.reason.clone(),
            banned_by: ban.banned_by.clone(),
            banned_at: if ban.active { Some(now) } else { None },
            updated_at: Some(now),
        };
        rows.push(row.clone());
        Ok(row)
    }

}
