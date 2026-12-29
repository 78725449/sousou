//! `menu` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl MenuStore for MemoryStorage {
    async fn list_menus(&self) -> Result<Vec<Menu>> {
        let mut out = self.menus.read().clone();
        out.sort_by_key(|m| m.id);
        Ok(out)
    }

    async fn get_menu(&self, menu_id: i64) -> Result<Option<Menu>> {
        Ok(self.menus.read().iter().find(|m| m.id == menu_id).cloned())
    }

    async fn create_menu(
        &self,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        let brand_name = brand_name.trim();
        let now = Utc::now();
        let mut rows = self.menus.write();
        if rows.iter().any(|m| m.brand_name.trim() == brand_name) {
            return Err(SousouError::Storage(DUPLICATE_BRAND_NAME.to_string()));
        }
        let menu = Menu {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            brand_name: brand_name.to_string(),
            official_channel: official_channel.trim().to_string(),
            menu_button: menu_button.trim().to_string(),
            created_at: now,
            updated_by,
            updated_at: now,
        };
        rows.push(menu.clone());
        Ok(menu)
    }

    async fn update_menu_brand(
        &self,
        menu_id: i64,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        let brand_name = brand_name.trim();
        let now = Utc::now();
        let mut rows = self.menus.write();
        let Some(idx) = rows.iter().position(|m| m.id == menu_id) else {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        };
        if rows
            .iter()
            .any(|m| m.id != menu_id && m.brand_name.trim() == brand_name)
        {
            return Err(SousouError::Storage(DUPLICATE_BRAND_NAME.to_string()));
        }
        let row = &mut rows[idx];
        row.brand_name = brand_name.to_string();
        row.official_channel = official_channel.trim().to_string();
        row.menu_button = menu_button.trim().to_string();
        row.updated_by = updated_by;
        row.updated_at = now;
        Ok(row.clone())
    }

    async fn get_bot_menu_binding(&self, bot_username: &str) -> Result<Option<i64>> {
        let key = normalize_public_username(bot_username);
        Ok(self.bot_menu_bindings.read().get(&key).copied())
    }

    async fn set_bot_menu_binding(
        &self,
        bot_username: &str,
        menu_id: Option<i64>,
    ) -> Result<bool> {
        let key = normalize_public_username(bot_username);
        let Some(menu_id) = menu_id else {
            self.bot_menu_bindings.write().remove(&key);
            return Ok(true);
        };
        if !self.menus.read().iter().any(|m| m.id == menu_id) {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        self.bot_menu_bindings.write().insert(key, menu_id);
        Ok(true)
    }

    async fn list_bot_menu_bindings(&self) -> Result<Vec<(String, i64)>> {
        let mut out: Vec<(String, i64)> = self
            .bot_menu_bindings
            .read()
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    async fn set_bot_parent(
        &self,
        bot_username: &str,
        parent_bot_username: Option<&str>,
    ) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let parent = parent_bot_username
            .map(|p| p.trim().trim_start_matches('@').to_ascii_lowercase())
            .filter(|p| !p.is_empty());
        let mut rows = self.bot_instances.write();
        let Some(row) = rows
            .iter_mut()
            .find(|i| i.bot_username.eq_ignore_ascii_case(&key))
        else {
            return Ok(false);
        };
        row.parent_bot_username = parent;
        row.updated_at = Utc::now();
        Ok(true)
    }

    async fn list_system_bots(&self) -> Result<Vec<BotInstance>> {
        let mut out: Vec<BotInstance> = self
            .bot_instances
            .read()
            .iter()
            .filter(|i| i.owner_tg_uid.is_none())
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.bot_username.to_ascii_lowercase().cmp(&b.bot_username.to_ascii_lowercase()))
        });
        Ok(out)
    }

    async fn list_ranking_defs(&self) -> Result<Vec<RankingDef>> {
        let mut rows = self.ranking_defs.read().clone();
        rows.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(rows)
    }

    async fn upsert_ranking_def(&self, def: &RankingDef) -> Result<RankingDef> {
        let mut rows = self.ranking_defs.write();
        if let Some(existing) = rows.iter_mut().find(|d| d.key == def.key) {
            *existing = def.clone();
            return Ok(existing.clone());
        }
        rows.push(def.clone());
        Ok(def.clone())
    }

    async fn list_ranking_entries(&self, def_key: &str) -> Result<Vec<RankingEntry>> {
        let mut rows: Vec<RankingEntry> = self
            .ranking_entries
            .read()
            .iter()
            .filter(|e| e.def_key == def_key)
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let sa = if a.sort > 0 { a.sort as i64 } else { i64::MAX };
            let sb = if b.sort > 0 { b.sort as i64 } else { i64::MAX };
            b.pinned
                .cmp(&a.pinned)
                .then(sa.cmp(&sb))
                .then(b.score.total_cmp(&a.score))
                .then(a.id.cmp(&b.id))
        });
        Ok(rows)
    }

    async fn upsert_ranking_entry(&self, entry: &RankingEntry) -> Result<RankingEntry> {
        let mut rows = self.ranking_entries.write();
        if let Some(existing) = rows
            .iter_mut()
            .find(|e| e.def_key == entry.def_key && e.target == entry.target)
        {
            existing.title = entry.title.clone();
            existing.kind = entry.kind.clone();
            existing.sort = entry.sort;
            existing.pinned = entry.pinned;
            existing.hidden = entry.hidden;
            existing.score = entry.score;
            existing.meta = entry.meta.clone();
            return Ok(existing.clone());
        }
        let row = RankingEntry {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            def_key: entry.def_key.clone(),
            target: entry.target.clone(),
            title: entry.title.clone(),
            kind: entry.kind.clone(),
            sort: entry.sort,
            pinned: entry.pinned,
            hidden: entry.hidden,
            score: entry.score,
            meta: entry.meta.clone(),
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn reorder_ranking_entries(&self, def_key: &str, ids: &[i64]) -> Result<usize> {
        let mut rows = self.ranking_entries.write();
        let mut updated = 0usize;
        for (i, id) in ids.iter().enumerate() {
            if let Some(row) = rows.iter_mut().find(|e| e.id == *id && e.def_key == def_key) {
                row.sort = ((i + 1) * 10) as i32;
                updated += 1;
            }
        }
        Ok(updated)
    }

    async fn delete_ranking_entry(&self, id: i64) -> Result<bool> {
        let mut rows = self.ranking_entries.write();
        let before = rows.len();
        rows.retain(|e| e.id != id);
        Ok(rows.len() != before)
    }

    async fn save_ranking_snapshot(&self, rank_key: &str, items: &serde_json::Value) -> Result<()> {
        self.ranking_snapshots.write().insert(
            rank_key.to_string(),
            RankingSnapshot {
                rank_key: rank_key.to_string(),
                computed_at: Some(Utc::now()),
                items: items.clone(),
            },
        );
        Ok(())
    }

    async fn get_ranking_snapshot(&self, rank_key: &str) -> Result<Option<RankingSnapshot>> {
        Ok(self.ranking_snapshots.read().get(rank_key).cloned())
    }

}
