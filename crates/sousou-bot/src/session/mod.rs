//! 会话存取（docs/command-subject-contract.md §5、§13.2）。
//!
//! 一次交互 = 一条 session（run）；`(user_id, chat_id)` 只保留一条 `active`。
//! 存哪由 `CommandFlowStore` 决定（生产 = DB，测试 = 内存）。
//! TTL 沿用现有 `SESSION_TTL = 600s`。

use std::sync::Arc;

use chrono::{Duration, Utc};
use sousou_core::flow::store::{FlowSession, CommandFlowStore};
use sousou_core::flow::SessionStatus;

/// 会话 TTL（秒）：沿用 `actions::SESSION_TTL = 600`。
pub const FLOW_SESSION_TTL_SECS: i64 = 600;

/// 一条新会话的过期时间（now + TTL）。
pub fn flow_session_expiry() -> chrono::DateTime<Utc> {
    Utc::now() + Duration::seconds(FLOW_SESSION_TTL_SECS)
}

/// 会话仓储：包一层 `CommandFlowStore`，只暴露「开/读/改/取消」四件事。
pub struct FlowSessionStore {
    store: Arc<dyn CommandFlowStore>,
}

impl FlowSessionStore {
    pub fn new(store: Arc<dyn CommandFlowStore>) -> Self {
        Self { store }
    }

    /// 开新 run：先把该 `(user_id, chat_id)` 的旧 `active` 置 `cancelled`，再插新行。
    pub async fn start(
        &self,
        menu_id: i64,
        revision_id: i64,
        user_id: i64,
        chat_id: i64,
        command: &str,
    ) -> sousou_core::Result<FlowSession> {
        let row = FlowSession {
            id: 0,
            menu_id,
            revision_id,
            user_id,
            chat_id,
            command: command.to_string(),
            step_id: String::new(),
            data: serde_json::json!({}),
            status: SessionStatus::Active.as_str().to_string(),
            expires_at: flow_session_expiry(),
        };
        self.store.start_flow_session(&row).await
    }

    /// 当前 `active` 会话（过期即当没有——读侧判定）。
    pub async fn active(
        &self,
        user_id: i64,
        chat_id: i64,
    ) -> sousou_core::Result<Option<FlowSession>> {
        let Some(s) = self.store.get_active_flow_session(user_id, chat_id).await? else {
            return Ok(None);
        };
        if s.expires_at <= Utc::now() {
            let mut expired = s;
            expired.status = SessionStatus::Expired.as_str().to_string();
            self.store.update_flow_session(&expired).await?;
            return Ok(None);
        }
        Ok(Some(s))
    }

    /// 取消当前 `active`（`/cancel` 或开新流程）。
    pub async fn cancel(&self, user_id: i64, chat_id: i64) -> sousou_core::Result<()> {
        self.store.cancel_active_flow_sessions(user_id, chat_id).await
    }

    /// 更新一步（改 `step_id` / `data` / `status`）。
    pub async fn update(&self, row: &FlowSession) -> sousou_core::Result<()> {
        self.store.update_flow_session(row).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ttl_is_the_existing_six_hundred_seconds() {
        assert_eq!(FLOW_SESSION_TTL_SECS, 600);
        let exp = flow_session_expiry();
        let delta = exp - Utc::now();
        assert!(delta.num_seconds() > 580 && delta.num_seconds() <= 600);
    }

    #[test]
    fn status_texts_are_snake_case() {
        assert_eq!(SessionStatus::Active.as_str(), "active");
        assert_eq!(SessionStatus::Done.as_str(), "done");
        assert_eq!(SessionStatus::Cancelled.as_str(), "cancelled");
        assert_eq!(SessionStatus::Expired.as_str(), "expired");
    }
}
