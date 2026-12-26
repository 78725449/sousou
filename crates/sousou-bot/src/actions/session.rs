//! 通用待续输入会话：只保存动作上下文，不定义流程协议。

use std::time::Instant;

use dashmap::DashMap;
use sousou_core::action::PendingActionSession;

#[derive(Debug, Clone)]
pub struct StoredActionSession {
    pub chat_id: i64,
    pub session: PendingActionSession,
    pub created_at: Instant,
}

impl StoredActionSession {
    pub fn new(chat_id: i64, session: PendingActionSession) -> Self {
        Self { chat_id, session, created_at: Instant::now() }
    }

    pub fn is_expired(&self, ttl: std::time::Duration) -> bool {
        self.created_at.elapsed() > ttl
    }
}

#[derive(Default)]
pub struct PendingActionSessions {
    inner: DashMap<i64, StoredActionSession>,
}

impl PendingActionSessions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, uid: i64, chat_id: i64, session: PendingActionSession) {
        self.inner
            .insert(uid, StoredActionSession::new(chat_id, session));
    }

    pub fn get(&self, uid: i64) -> Option<StoredActionSession> {
        self.inner.get(&uid).map(|r| r.clone())
    }

    pub fn take(&self, uid: i64) -> Option<StoredActionSession> {
        self.inner.remove(&uid).map(|(_, v)| v)
    }

    pub fn remove(&self, uid: i64) {
        self.inner.remove(&uid);
    }

    pub fn set_session(&self, uid: i64, mut stored: StoredActionSession) {
        stored.created_at = Instant::now();
        self.inner.insert(uid, stored);
    }

    pub fn prune(&self, ttl: std::time::Duration) {
        self.inner.retain(|_, v| !v.is_expired(ttl));
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::ids::ActionId;
    use std::collections::BTreeMap;

    fn sample_session() -> PendingActionSession {
        PendingActionSession {
            action_id: ActionId::new("wallet.withdraw.request"),
            step: "withdraw_request".into(),
            partial_inputs: BTreeMap::new(),
            prompt_message_id: 12,
            expires_at_unix_ms: 0,
        }
    }

    #[test]
    fn pending_session_round_trip_and_take() {
        let sessions = PendingActionSessions::new();
        assert!(sessions.is_empty());
        sessions.set(42, 99, sample_session());
        let stored = sessions.get(42).unwrap();
        assert_eq!(stored.chat_id, 99);
        assert_eq!(stored.session.prompt_message_id, 12);
        let taken = sessions.take(42).unwrap();
        assert_eq!(taken.session.step, "withdraw_request");
        assert!(sessions.get(42).is_none());
    }

    #[test]
    fn expired_sessions_are_pruned() {
        let sessions = PendingActionSessions::new();
        sessions.set(7, 8, sample_session());
        std::thread::sleep(std::time::Duration::from_millis(2));
        sessions.prune(std::time::Duration::from_millis(1));
        assert!(sessions.get(7).is_none());
    }
}
