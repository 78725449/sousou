//! `safety` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl SafetyStore for PostgresRedisStorage {
    async fn is_peer_blacklisted(&self, peer_id: i64, username: Option<&str>) -> Result<bool> {
        let pid_str = peer_id.to_string();
        let uname = username.unwrap_or_default().to_ascii_lowercase();
        let row = sqlx::query(
            "SELECT 1 FROM blacklist_rules WHERE (rule_type = 'peer_id' AND pattern = $1) OR (rule_type = 'username' AND LOWER(pattern) = $2) LIMIT 1",
        )
        .bind(pid_str)
        .bind(uname)
        .fetch_optional(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.is_some())
    }

    async fn blacklisted_peers(&self, peers: &[(i64, Option<String>)]) -> Result<std::collections::HashSet<i64>> {
        if peers.is_empty() {
            return Ok(Default::default());
        }
        let ids: Vec<String> = peers.iter().map(|(id, _)| id.to_string()).collect();
        let names: Vec<String> = peers.iter().filter_map(|(_, u)| u.as_ref().map(|u| u.to_ascii_lowercase())).collect();
        let rows = sqlx::query(
            "SELECT rule_type, LOWER(pattern) AS pattern FROM blacklist_rules \
             WHERE (rule_type = 'peer_id' AND pattern = ANY($1)) OR (rule_type = 'username' AND LOWER(pattern) = ANY($2))",
        )
        .bind(&ids)
        .bind(&names)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        let mut hit_ids = std::collections::HashSet::new();
        let mut hit_names = std::collections::HashSet::new();
        for r in &rows {
            let pattern: String = r.try_get("pattern").unwrap_or_default();
            match r.try_get::<String, _>("rule_type").unwrap_or_default().as_str() {
                "peer_id" => {
                    hit_ids.insert(pattern);
                }
                _ => {
                    hit_names.insert(pattern);
                }
            }
        }
        Ok(peers
            .iter()
            .filter(|(id, u)| {
                hit_ids.contains(&id.to_string()) || u.as_ref().is_some_and(|u| hit_names.contains(&u.to_ascii_lowercase()))
            })
            .map(|(id, _)| *id)
            .collect())
    }

    async fn add_blacklist_rule(&self, rule_type: &str, pattern: &str, reason: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO blacklist_rules (rule_type, pattern, reason) VALUES ($1, $2, $3) ON CONFLICT (pattern) DO NOTHING",
        )
        .bind(rule_type)
        .bind(pattern)
        .bind(reason)
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        if rule_type == "peer_id" {
            if let Ok(pid) = pattern.parse::<i64>() {
                self.set_peer_status(pid, "hidden").await?;
            }
        } else if rule_type == "username" {
            sqlx::query("UPDATE tg_peers SET status = 'hidden', updated_at = NOW() WHERE LOWER(username) = LOWER($1)")
                .bind(pattern.trim_start_matches('@'))
                .execute(&self.pg)
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }

    async fn list_blacklist_rules(&self) -> Result<Vec<(i64, String, String, String)>> {
        let rows = sqlx::query("SELECT id, rule_type, pattern, reason FROM blacklist_rules ORDER BY id DESC")
            .fetch_all(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| (r.get("id"), r.get("rule_type"), r.get("pattern"), r.get("reason")))
            .collect())
    }

    async fn upsert_group_settings(&self, s: &GroupSettings) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO group_settings (
                chat_id, chat_title, chat_username, owner_tg_uid, trigger_mode, auto_delete_secs,
                allow_public_index, safe_mode, search_enabled, search_max_units,
                search_rate_per_user_min, search_rate_per_chat_min, admin_exempt,
                welcome_config, captcha_enabled, shield_words,
                timed_ads, menu_config, chat_type, bot_is_admin, self_promo_enabled, capabilities,
                bot_permissions, collector_state, collector_verified_at, updated_at
            )
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,NOW())
            ON CONFLICT (chat_id) DO UPDATE SET
                chat_title = EXCLUDED.chat_title,
                chat_username = EXCLUDED.chat_username,
                trigger_mode = EXCLUDED.trigger_mode,
                auto_delete_secs = EXCLUDED.auto_delete_secs,
                allow_public_index = EXCLUDED.allow_public_index,
                safe_mode = EXCLUDED.safe_mode,
                search_enabled = EXCLUDED.search_enabled,
                search_max_units = EXCLUDED.search_max_units,
                search_rate_per_user_min = EXCLUDED.search_rate_per_user_min,
                search_rate_per_chat_min = EXCLUDED.search_rate_per_chat_min,
                admin_exempt = EXCLUDED.admin_exempt,
                welcome_config = EXCLUDED.welcome_config,
                captcha_enabled = EXCLUDED.captcha_enabled,
                shield_words = EXCLUDED.shield_words,
                timed_ads = EXCLUDED.timed_ads,
                menu_config = EXCLUDED.menu_config,
                chat_type = EXCLUDED.chat_type,
                bot_is_admin = EXCLUDED.bot_is_admin,
                self_promo_enabled = EXCLUDED.self_promo_enabled,
                capabilities = EXCLUDED.capabilities,
                bot_permissions = EXCLUDED.bot_permissions,
                collector_state = EXCLUDED.collector_state,
                collector_verified_at = EXCLUDED.collector_verified_at,
                updated_at = NOW()
            "#,
        )
        .bind(s.chat_id)
        .bind(&s.chat_title)
        .bind(&s.chat_username)
        .bind(s.owner_tg_uid)
        .bind(&s.trigger_mode)
        .bind(s.auto_delete_secs as i32)
        .bind(s.allow_public_index)
        .bind(s.safe_mode)
        .bind(s.search_enabled)
        .bind(s.search_max_units as i32)
        .bind(s.search_rate_per_user_min as i32)
        .bind(s.search_rate_per_chat_min as i32)
        .bind(s.admin_exempt)
        .bind(&s.welcome_config)
        .bind(s.captcha_enabled)
        .bind(&s.shield_words)
        .bind(&s.timed_ads)
        .bind(&s.menu_config)
        .bind(if s.chat_type.is_empty() { "group" } else { s.chat_type.as_str() })
        .bind(s.bot_is_admin)
        .bind(s.self_promo_enabled)
        .bind(&s.capabilities)
        .bind(&s.bot_permissions)
        .bind(&s.collector_state)
        .bind(s.collector_verified_at)
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(())
    }

    async fn get_group_settings(&self, chat_id: i64) -> Result<Option<GroupSettings>> {
        let row = sqlx::query("SELECT * FROM group_settings WHERE chat_id = $1")
            .bind(chat_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.map(|r| GroupSettings {
            chat_id: r.get("chat_id"),
            chat_title: r.get("chat_title"),
            chat_username: r.get("chat_username"),
            owner_tg_uid: r.get("owner_tg_uid"),
            trigger_mode: r.get("trigger_mode"),
            auto_delete_secs: r.get::<i32, _>("auto_delete_secs") as u32,
            allow_public_index: r.get("allow_public_index"),
            safe_mode: r.get("safe_mode"),
            search_enabled: r.try_get::<bool, _>("search_enabled").unwrap_or(true),
            search_max_units: r.try_get::<i32, _>("search_max_units").unwrap_or(20) as u32,
            search_rate_per_user_min: r.try_get::<i32, _>("search_rate_per_user_min").unwrap_or(30) as u32,
            search_rate_per_chat_min: r.try_get::<i32, _>("search_rate_per_chat_min").unwrap_or(20) as u32,
            admin_exempt: r.try_get::<bool, _>("admin_exempt").unwrap_or(true),
            welcome_config: r.get("welcome_config"),
            captcha_enabled: r.get("captcha_enabled"),
            shield_words: r.get("shield_words"),
            timed_ads: r.get("timed_ads"),
            menu_config: r.get("menu_config"),
            capabilities: r.try_get("capabilities").unwrap_or(serde_json::json!({})),
            chat_type: r.try_get::<String, _>("chat_type").unwrap_or_default(),
            bot_is_admin: r.try_get::<bool, _>("bot_is_admin").unwrap_or(false),
            bot_permissions: r.try_get("bot_permissions").unwrap_or(serde_json::json!({})),
            collector_state: r.try_get::<String, _>("collector_state").unwrap_or_else(|_| "inactive".to_string()),
            collector_verified_at: r.try_get("collector_verified_at").ok(),
            self_promo_enabled: r.try_get::<bool, _>("self_promo_enabled").unwrap_or(false),
            created_at: r.try_get::<DateTime<Utc>, _>("created_at").ok(),
            updated_at: r.try_get::<DateTime<Utc>, _>("updated_at").ok(),
        }))
    }

    async fn list_group_settings(&self) -> Result<Vec<GroupSettings>> {
        let rows = sqlx::query("SELECT * FROM group_settings ORDER BY updated_at DESC NULLS LAST")
            .fetch_all(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| GroupSettings {
                chat_id: r.get("chat_id"),
                chat_title: r.get("chat_title"),
                chat_username: r.get("chat_username"),
                owner_tg_uid: r.get("owner_tg_uid"),
                trigger_mode: r.get("trigger_mode"),
                auto_delete_secs: r.get::<i32, _>("auto_delete_secs") as u32,
                allow_public_index: r.get("allow_public_index"),
                safe_mode: r.get("safe_mode"),
                search_enabled: r.try_get::<bool, _>("search_enabled").unwrap_or(true),
                search_max_units: r.try_get::<i32, _>("search_max_units").unwrap_or(20) as u32,
                search_rate_per_user_min: r.try_get::<i32, _>("search_rate_per_user_min").unwrap_or(30) as u32,
                search_rate_per_chat_min: r.try_get::<i32, _>("search_rate_per_chat_min").unwrap_or(20) as u32,
                admin_exempt: r.try_get::<bool, _>("admin_exempt").unwrap_or(true),
                welcome_config: r.get("welcome_config"),
                captcha_enabled: r.get("captcha_enabled"),
                shield_words: r.get("shield_words"),
                timed_ads: r.get("timed_ads"),
                menu_config: r.get("menu_config"),
                capabilities: r.try_get("capabilities").unwrap_or(serde_json::json!({})),
                chat_type: r.try_get::<String, _>("chat_type").unwrap_or_default(),
                bot_is_admin: r.try_get::<bool, _>("bot_is_admin").unwrap_or(false),
            bot_permissions: r.try_get("bot_permissions").unwrap_or(serde_json::json!({})),
            collector_state: r.try_get::<String, _>("collector_state").unwrap_or_else(|_| "inactive".to_string()),
            collector_verified_at: r.try_get("collector_verified_at").ok(),
                self_promo_enabled: r.try_get::<bool, _>("self_promo_enabled").unwrap_or(false),
                created_at: r.try_get::<DateTime<Utc>, _>("created_at").ok(),
                updated_at: r.try_get::<DateTime<Utc>, _>("updated_at").ok(),
            })
            .collect())
    }

    async fn list_group_settings_by_owner(&self, owner_tg_uid: i64) -> Result<Vec<GroupSettings>> {
        let rows = sqlx::query(
            "SELECT * FROM group_settings WHERE owner_tg_uid = $1 ORDER BY updated_at DESC",
        )
        .bind(owner_tg_uid)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| GroupSettings {
                chat_id: r.get("chat_id"),
                chat_title: r.get("chat_title"),
                chat_username: r.get("chat_username"),
                owner_tg_uid: r.get("owner_tg_uid"),
                chat_type: r.try_get::<String, _>("chat_type").unwrap_or_default(),
                trigger_mode: r.get("trigger_mode"),
                auto_delete_secs: r.get::<i32, _>("auto_delete_secs") as u32,
                allow_public_index: r.get("allow_public_index"),
                safe_mode: r.get("safe_mode"),
                search_enabled: r.try_get::<bool, _>("search_enabled").unwrap_or(true),
                search_max_units: r.try_get::<i32, _>("search_max_units").unwrap_or(20) as u32,
                search_rate_per_user_min: r.try_get::<i32, _>("search_rate_per_user_min").unwrap_or(30) as u32,
                search_rate_per_chat_min: r.try_get::<i32, _>("search_rate_per_chat_min").unwrap_or(20) as u32,
                admin_exempt: r.try_get::<bool, _>("admin_exempt").unwrap_or(true),
                welcome_config: r.get("welcome_config"),
                captcha_enabled: r.get("captcha_enabled"),
                shield_words: r.get("shield_words"),
                timed_ads: r.get("timed_ads"),
                menu_config: r.get("menu_config"),
                capabilities: r.try_get("capabilities").unwrap_or(serde_json::json!({})),
                bot_is_admin: r.try_get::<bool, _>("bot_is_admin").unwrap_or(false),
            bot_permissions: r.try_get("bot_permissions").unwrap_or(serde_json::json!({})),
            collector_state: r.try_get::<String, _>("collector_state").unwrap_or_else(|_| "inactive".to_string()),
            collector_verified_at: r.try_get("collector_verified_at").ok(),
                self_promo_enabled: r.try_get::<bool, _>("self_promo_enabled").unwrap_or(false),
                created_at: r.try_get::<DateTime<Utc>, _>("created_at").ok(),
                updated_at: r.try_get::<DateTime<Utc>, _>("updated_at").ok(),
            })
            .collect())
    }

}
