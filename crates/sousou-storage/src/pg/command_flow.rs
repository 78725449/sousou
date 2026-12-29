//! `command_flow` 域（PostgresRedisStorage）：「命令是主体」五张表（§5）。

use super::*;
use sousou_core::flow::store::{
    CommandFlowStore, CopyOverride, FlowEntry, FlowRevision, FlowSession, NavButton,
};

fn row_to_override(row: &sqlx::postgres::PgRow) -> CopyOverride {
    CopyOverride {
        menu_id: row.get("menu_id"),
        target_kind: row.get("target_kind"),
        target_id: row.get("target_id"),
        field: row.get("field"),
        value: row.get("value"),
    }
}

fn row_to_nav_button(row: &sqlx::postgres::PgRow) -> NavButton {
    NavButton {
        id: row.get("id"),
        menu_id: row.get("menu_id"),
        owner_kind: row.get("owner_kind"),
        owner_id: row.get("owner_id"),
        binding_kind: row.get("binding_kind"),
        binding_ref: row.get("binding_ref"),
        label: row.get("label"),
        sort: row.get("sort"),
    }
}

fn row_to_entry(row: &sqlx::postgres::PgRow) -> FlowEntry {
    FlowEntry {
        menu_id: row.get("menu_id"),
        kind: row.get("kind"),
        ref_id: row.get("ref"),
        published: row.get("published"),
        sort: row.get("sort"),
    }
}

fn row_to_revision(row: &sqlx::postgres::PgRow) -> FlowRevision {
    FlowRevision {
        id: row.get("id"),
        menu_id: row.get("menu_id"),
        payload: row.get("payload"),
        published_at: row.get("published_at"),
        published_by: row.get("published_by"),
    }
}

fn row_to_session(row: &sqlx::postgres::PgRow) -> FlowSession {
    FlowSession {
        id: row.get("id"),
        menu_id: row.get("menu_id"),
        revision_id: row.get("revision_id"),
        user_id: row.get("user_id"),
        chat_id: row.get("chat_id"),
        command: row.get("command"),
        step_id: row.get("step_id"),
        data: row.get("data"),
        status: row.get("status"),
        expires_at: row.get("expires_at"),
    }
}

#[async_trait]
impl CommandFlowStore for PostgresRedisStorage {
    async fn list_copy_overrides(&self, menu_id: i64) -> Result<Vec<CopyOverride>> {
        let rows = sqlx::query(
            r#"SELECT menu_id, target_kind, target_id, field, value
                 FROM copy_override WHERE menu_id = $1
                 ORDER BY target_kind, target_id, field"#,
        )
        .bind(menu_id)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_override).collect())
    }

    async fn upsert_copy_override(&self, row: &CopyOverride) -> Result<()> {
        sqlx::query(
            r#"INSERT INTO copy_override (menu_id, target_kind, target_id, field, value)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (menu_id, target_kind, target_id, field)
                 DO UPDATE SET value = EXCLUDED.value, updated_at = NOW()"#,
        )
        .bind(row.menu_id)
        .bind(&row.target_kind)
        .bind(&row.target_id)
        .bind(&row.field)
        .bind(&row.value)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_copy_override(
        &self,
        menu_id: i64,
        target_kind: &str,
        target_id: &str,
        field: &str,
    ) -> Result<()> {
        sqlx::query(
            r#"DELETE FROM copy_override
                 WHERE menu_id = $1 AND target_kind = $2 AND target_id = $3 AND field = $4"#,
        )
        .bind(menu_id)
        .bind(target_kind)
        .bind(target_id)
        .bind(field)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_nav_buttons(&self, menu_id: i64) -> Result<Vec<NavButton>> {
        let rows = sqlx::query(
            r#"SELECT id, menu_id, owner_kind, owner_id, binding_kind, binding_ref, label, sort
                 FROM nav_button WHERE menu_id = $1 ORDER BY sort, id"#,
        )
        .bind(menu_id)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_nav_button).collect())
    }

    async fn upsert_nav_button(&self, row: &NavButton) -> Result<i64> {
        if row.id > 0 {
            let res = sqlx::query(
                r#"UPDATE nav_button
                      SET owner_kind = $2, owner_id = $3, binding_kind = $4,
                          binding_ref = $5, label = $6, sort = $7, updated_at = NOW()
                    WHERE id = $1 AND menu_id = $8"#,
            )
            .bind(row.id)
            .bind(&row.owner_kind)
            .bind(&row.owner_id)
            .bind(&row.binding_kind)
            .bind(&row.binding_ref)
            .bind(&row.label)
            .bind(row.sort)
            .bind(row.menu_id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
            if res.rows_affected() > 0 {
                return Ok(row.id);
            }
        }
        let id: i64 = sqlx::query_scalar(
            r#"INSERT INTO nav_button
                   (menu_id, owner_kind, owner_id, binding_kind, binding_ref, label, sort)
                 VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"#,
        )
        .bind(row.menu_id)
        .bind(&row.owner_kind)
        .bind(&row.owner_id)
        .bind(&row.binding_kind)
        .bind(&row.binding_ref)
        .bind(&row.label)
        .bind(row.sort)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(id)
    }

    async fn delete_nav_button(&self, menu_id: i64, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM nav_button WHERE menu_id = $1 AND id = $2")
            .bind(menu_id)
            .bind(id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn list_entries(&self, menu_id: i64) -> Result<Vec<FlowEntry>> {
        let rows = sqlx::query(
            r#"SELECT menu_id, kind, ref, published, sort
                 FROM entry WHERE menu_id = $1 ORDER BY sort, kind, ref"#,
        )
        .bind(menu_id)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_entry).collect())
    }

    async fn upsert_entry(&self, row: &FlowEntry) -> Result<()> {
        sqlx::query(
            r#"INSERT INTO entry (menu_id, kind, ref, published, sort)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (menu_id, kind, ref)
                 DO UPDATE SET published = EXCLUDED.published, sort = EXCLUDED.sort,
                               updated_at = NOW()"#,
        )
        .bind(row.menu_id)
        .bind(&row.kind)
        .bind(&row.ref_id)
        .bind(row.published)
        .bind(row.sort)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_entry(&self, menu_id: i64, kind: &str, ref_id: &str) -> Result<()> {
        sqlx::query("DELETE FROM entry WHERE menu_id = $1 AND kind = $2 AND ref = $3")
            .bind(menu_id)
            .bind(kind)
            .bind(ref_id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn insert_flow_revision(
        &self,
        menu_id: i64,
        payload: &serde_json::Value,
        published_by: Option<i64>,
    ) -> Result<FlowRevision> {
        let row = sqlx::query(
            r#"INSERT INTO revision (menu_id, payload, published_by)
                 VALUES ($1, $2, $3)
                 RETURNING id, menu_id, payload, published_at, published_by"#,
        )
        .bind(menu_id)
        .bind(payload)
        .bind(published_by)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_revision(&row))
    }

    async fn list_flow_revisions(&self, menu_id: i64) -> Result<Vec<FlowRevision>> {
        let rows = sqlx::query(
            r#"SELECT id, menu_id, payload, published_at, published_by
                 FROM revision WHERE menu_id = $1 ORDER BY id DESC"#,
        )
        .bind(menu_id)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_revision).collect())
    }

    async fn get_flow_revision(&self, id: i64) -> Result<Option<FlowRevision>> {
        let row = sqlx::query(
            r#"SELECT id, menu_id, payload, published_at, published_by
                 FROM revision WHERE id = $1"#,
        )
        .bind(id)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_revision))
    }

    async fn start_flow_session(&self, row: &FlowSession) -> Result<FlowSession> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        sqlx::query(
            r#"UPDATE session SET status = 'cancelled', updated_at = NOW()
                 WHERE user_id = $1 AND chat_id = $2 AND status = 'active'"#,
        )
        .bind(row.user_id)
        .bind(row.chat_id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let inserted = sqlx::query(
            r#"INSERT INTO session
                   (menu_id, revision_id, user_id, chat_id, command, step_id, data, status, expires_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, 'active', $8)
                 RETURNING id, menu_id, revision_id, user_id, chat_id, command,
                           step_id, data, status, expires_at"#,
        )
        .bind(row.menu_id)
        .bind(row.revision_id)
        .bind(row.user_id)
        .bind(row.chat_id)
        .bind(&row.command)
        .bind(&row.step_id)
        .bind(&row.data)
        .bind(row.expires_at)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(row_to_session(&inserted))
    }

    async fn get_active_flow_session(
        &self,
        user_id: i64,
        chat_id: i64,
    ) -> Result<Option<FlowSession>> {
        let row = sqlx::query(
            r#"SELECT id, menu_id, revision_id, user_id, chat_id, command,
                      step_id, data, status, expires_at
                 FROM session
                WHERE user_id = $1 AND chat_id = $2 AND status = 'active'
                ORDER BY id DESC LIMIT 1"#,
        )
        .bind(user_id)
        .bind(chat_id)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_session))
    }

    async fn update_flow_session(&self, row: &FlowSession) -> Result<()> {
        sqlx::query(
            r#"UPDATE session
                  SET step_id = $2, data = $3, status = $4, expires_at = $5, updated_at = NOW()
                WHERE id = $1"#,
        )
        .bind(row.id)
        .bind(&row.step_id)
        .bind(&row.data)
        .bind(&row.status)
        .bind(row.expires_at)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn cancel_active_flow_sessions(&self, user_id: i64, chat_id: i64) -> Result<()> {
        sqlx::query(
            r#"UPDATE session SET status = 'cancelled', updated_at = NOW()
                 WHERE user_id = $1 AND chat_id = $2 AND status = 'active'"#,
        )
        .bind(user_id)
        .bind(chat_id)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}
