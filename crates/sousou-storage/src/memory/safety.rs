//! `safety` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl SafetyStore for MemoryStorage {
    async fn is_peer_blacklisted(&self, peer_id: i64, username: Option<&str>) -> Result<bool> {
        let rules = self.blacklist.read();
        let pid_str = peer_id.to_string();
        let uname = username.unwrap_or_default().to_ascii_lowercase();
        Ok(rules.iter().any(|(_, rtype, pat, _)| match rtype.as_str() {
            "peer_id" => pat == &pid_str,
            "username" => !uname.is_empty() && pat.to_ascii_lowercase() == uname,
            _ => false,
        }))
    }

    async fn add_blacklist_rule(&self, rule_type: &str, pattern: &str, reason: &str) -> Result<()> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut rules = self.blacklist.write();
        if !rules.iter().any(|(_, _, p, _)| p == pattern) {
            rules.push((id, rule_type.to_string(), pattern.to_string(), reason.to_string()));
        }
        if rule_type == "peer_id" {
            if let Ok(pid) = pattern.parse::<i64>() {
                if let Some(mut p) = self.peers.get_mut(&pid) {
                    p.status = PEER_STATUS_HIDDEN.to_string();
                }
            }
        } else if rule_type == "username" {
            let uname = pattern.trim_start_matches('@').to_ascii_lowercase();
            for mut p in self.peers.iter_mut() {
                if p.username.as_deref().map(|u| u.to_ascii_lowercase()) == Some(uname.clone()) {
                    p.status = PEER_STATUS_HIDDEN.to_string();
                }
            }
        }
        Ok(())
    }

    async fn list_blacklist_rules(&self) -> Result<Vec<(i64, String, String, String)>> {
        Ok(self.blacklist.read().clone())
    }

    async fn upsert_group_settings(&self, settings: &GroupSettings) -> Result<()> {
        let now = Utc::now();
        let mut s = settings.clone();
        if s.created_at.is_none() {
            let prev = self.groups.get(&s.chat_id).and_then(|g| g.created_at);
            s.created_at = prev.or(Some(now));
        }
        s.updated_at = Some(now);
        self.groups.insert(s.chat_id, s);
        Ok(())
    }

    async fn get_group_settings(&self, chat_id: i64) -> Result<Option<GroupSettings>> {
        Ok(self.groups.get(&chat_id).map(|g| g.clone()))
    }

    async fn list_group_settings(&self) -> Result<Vec<GroupSettings>> {
        let mut out: Vec<GroupSettings> = self.groups.iter().map(|g| g.value().clone()).collect();
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(out)
    }

    async fn list_group_settings_by_owner(&self, owner_tg_uid: i64) -> Result<Vec<GroupSettings>> {
        let mut out: Vec<GroupSettings> = self
            .groups
            .iter()
            .filter(|g| g.value().owner_tg_uid == owner_tg_uid)
            .map(|g| g.value().clone())
            .collect();
        out.sort_by(|a, b| a.chat_title.cmp(&b.chat_title));
        Ok(out)
    }

}
