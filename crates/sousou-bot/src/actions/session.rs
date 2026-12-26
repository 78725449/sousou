//! 通用待续输入会话：只保存动作上下文，不定义流程协议。

use std::time::Instant;

use chrono::Utc;
use dashmap::DashMap;
use sousou_core::action::PendingActionSession;

/// 补全会话的绝对过期时间（unix 毫秒）：`PendingActionSession::expires_at_unix_ms`
/// 在提示发出时由 `action_runtime::save_prompt` 赋值，供读侧做真判定。
pub fn session_expiry_unix_ms(ttl: std::time::Duration) -> u64 {
    (Utc::now().timestamp_millis().max(0) as u64).saturating_add(ttl.as_millis() as u64)
}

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

    /// `ttl` 是进程内单调时钟兜底；`session.expires_at_unix_ms` 是会话自带的
    /// 绝对过期时间（`0` = 未赋值，视为不过期），两把尺子任一判定过期即过期。
    pub fn is_expired(&self, ttl: std::time::Duration) -> bool {
        self.created_at.elapsed() > ttl || self.session_expired()
    }

    /// 会话自带的绝对过期时间是否已到（`expires_at_unix_ms == 0` 表示未赋值）。
    pub fn session_expired(&self) -> bool {
        let expires_at = self.session.expires_at_unix_ms;
        expires_at > 0 && Utc::now().timestamp_millis() as u64 > expires_at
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

    /// S-3：`expires_at_unix_ms` 是会话自带的绝对过期时间，读侧必须真正消费它；
    /// `0` 表示未赋值（不过期），仍由 `SESSION_TTL` 兜底。
    #[test]
    fn session_absolute_expiry_is_the_declared_deadline() {
        let mut future = sample_session();
        future.expires_at_unix_ms = session_expiry_unix_ms(std::time::Duration::from_secs(600));
        let stored = StoredActionSession::new(1, future);
        assert!(!stored.session_expired(), "600s in the future is not expired");
        assert!(!stored.is_expired(std::time::Duration::from_secs(600)));

        let mut past = sample_session();
        past.expires_at_unix_ms = 1; // 1970 年的绝对时间，早已过期
        let expired = StoredActionSession::new(1, past);
        assert!(expired.session_expired());
        // 单调时钟还没到 SESSION_TTL，绝对过期时间也要能独立判定为过期。
        assert!(expired.is_expired(std::time::Duration::from_secs(600)));

        // 未赋值（0）时只看单调时钟，不会被误判为过期。
        assert!(!StoredActionSession::new(1, sample_session()).session_expired());
    }
}
