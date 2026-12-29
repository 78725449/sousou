//! `command_flow` 域（MemoryStorage）：「命令是主体」五张表（§5）。

use super::*;
use sousou_core::flow::store::{
    CommandFlowStore, CopyOverride, FlowEntry, FlowRevision, FlowSession, NavButton,
};

#[async_trait]
impl CommandFlowStore for MemoryStorage {
    async fn list_copy_overrides(&self, menu_id: i64) -> Result<Vec<CopyOverride>> {
        let mut out: Vec<CopyOverride> = self
            .copy_overrides
            .read()
            .iter()
            .filter(|o| o.menu_id == menu_id)
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            (&a.target_kind, &a.target_id, &a.field).cmp(&(&b.target_kind, &b.target_id, &b.field))
        });
        Ok(out)
    }

    async fn upsert_copy_override(&self, row: &CopyOverride) -> Result<()> {
        let mut rows = self.copy_overrides.write();
        if let Some(existing) = rows.iter_mut().find(|o| {
            o.menu_id == row.menu_id
                && o.target_kind == row.target_kind
                && o.target_id == row.target_id
                && o.field == row.field
        }) {
            existing.value = row.value.clone();
        } else {
            rows.push(row.clone());
        }
        Ok(())
    }

    async fn delete_copy_override(
        &self,
        menu_id: i64,
        target_kind: &str,
        target_id: &str,
        field: &str,
    ) -> Result<()> {
        let mut rows = self.copy_overrides.write();
        rows.retain(|o| {
            !(o.menu_id == menu_id
                && o.target_kind == target_kind
                && o.target_id == target_id
                && o.field == field)
        });
        Ok(())
    }

    async fn list_nav_buttons(&self, menu_id: i64) -> Result<Vec<NavButton>> {
        let mut out: Vec<NavButton> = self
            .nav_buttons
            .read()
            .iter()
            .filter(|b| b.menu_id == menu_id)
            .cloned()
            .collect();
        out.sort_by_key(|b| (b.sort, b.id));
        Ok(out)
    }

    async fn upsert_nav_button(&self, row: &NavButton) -> Result<i64> {
        let mut rows = self.nav_buttons.write();
        if row.id > 0 {
            if let Some(existing) = rows.iter_mut().find(|b| b.id == row.id) {
                *existing = row.clone();
                return Ok(row.id);
            }
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut new_row = row.clone();
        new_row.id = id;
        rows.push(new_row);
        Ok(id)
    }

    async fn delete_nav_button(&self, menu_id: i64, id: i64) -> Result<()> {
        let mut rows = self.nav_buttons.write();
        rows.retain(|b| !(b.menu_id == menu_id && b.id == id));
        Ok(())
    }

    async fn list_entries(&self, menu_id: i64) -> Result<Vec<FlowEntry>> {
        let mut out: Vec<FlowEntry> = self
            .flow_entries
            .read()
            .iter()
            .filter(|e| e.menu_id == menu_id)
            .cloned()
            .collect();
        out.sort_by_key(|e| e.sort);
        Ok(out)
    }

    async fn upsert_entry(&self, row: &FlowEntry) -> Result<()> {
        let mut rows = self.flow_entries.write();
        if let Some(existing) = rows.iter_mut().find(|e| {
            e.menu_id == row.menu_id && e.kind == row.kind && e.ref_id == row.ref_id
        }) {
            *existing = row.clone();
        } else {
            rows.push(row.clone());
        }
        Ok(())
    }

    async fn delete_entry(&self, menu_id: i64, kind: &str, ref_id: &str) -> Result<()> {
        let mut rows = self.flow_entries.write();
        rows.retain(|e| !(e.menu_id == menu_id && e.kind == kind && e.ref_id == ref_id));
        Ok(())
    }

    async fn insert_flow_revision(
        &self,
        menu_id: i64,
        payload: &serde_json::Value,
        published_by: Option<i64>,
    ) -> Result<FlowRevision> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let row = FlowRevision {
            id,
            menu_id,
            payload: payload.clone(),
            published_at: Utc::now(),
            published_by,
        };
        self.flow_revisions.write().push(row.clone());
        Ok(row)
    }

    async fn list_flow_revisions(&self, menu_id: i64) -> Result<Vec<FlowRevision>> {
        let mut out: Vec<FlowRevision> = self
            .flow_revisions
            .read()
            .iter()
            .filter(|r| r.menu_id == menu_id)
            .cloned()
            .collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.id));
        Ok(out)
    }

    async fn get_flow_revision(&self, id: i64) -> Result<Option<FlowRevision>> {
        Ok(self.flow_revisions.read().iter().find(|r| r.id == id).cloned())
    }

    async fn start_flow_session(&self, row: &FlowSession) -> Result<FlowSession> {
        let mut rows = self.flow_sessions.write();
        for existing in rows.iter_mut() {
            if existing.user_id == row.user_id
                && existing.chat_id == row.chat_id
                && existing.status == "active"
            {
                existing.status = "cancelled".to_string();
            }
        }
        let mut new_row = row.clone();
        new_row.id = self.next_id.fetch_add(1, Ordering::Relaxed);
        new_row.status = "active".to_string();
        rows.push(new_row.clone());
        Ok(new_row)
    }

    async fn get_active_flow_session(
        &self,
        user_id: i64,
        chat_id: i64,
    ) -> Result<Option<FlowSession>> {
        Ok(self
            .flow_sessions
            .read()
            .iter()
            .find(|s| s.user_id == user_id && s.chat_id == chat_id && s.status == "active")
            .cloned())
    }

    async fn update_flow_session(&self, row: &FlowSession) -> Result<()> {
        let mut rows = self.flow_sessions.write();
        if let Some(existing) = rows.iter_mut().find(|s| s.id == row.id) {
            *existing = row.clone();
        }
        Ok(())
    }

    async fn cancel_active_flow_sessions(&self, user_id: i64, chat_id: i64) -> Result<()> {
        let mut rows = self.flow_sessions.write();
        for existing in rows.iter_mut() {
            if existing.user_id == user_id
                && existing.chat_id == chat_id
                && existing.status == "active"
            {
                existing.status = "cancelled".to_string();
            }
        }
        Ok(())
    }
}
