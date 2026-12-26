//! 通用待续输入会话：只保存动作上下文，不定义流程协议。
//!
//! S-2：会话以进程内 `DashMap` 为快路径，同时可选地镜像到 storage 的 KV
//! （`get_setting` / `put_setting`），这样进程重启后仍能接上用户的补充输入，
//! 多节点也能共享同一份会话（key 前缀 `action_session:{uid}`）。

use std::sync::Arc;
use std::time::Instant;

use chrono::Utc;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use sousou_core::action::PendingActionSession;
use sousou_core::traits::StorageRepository;

/// 持久化 KV 的 key 前缀：`action_session:{uid}`（便于按前缀排查）。
pub const ACTION_SESSION_KEY_PREFIX: &str = "action_session:";

/// 某 uid 的会话在 storage KV 里的键。
pub fn session_storage_key(uid: i64) -> String {
    format!("{ACTION_SESSION_KEY_PREFIX}{uid}")
}

/// 持久化记录：`StoredActionSession::created_at` 是进程内单调时钟，无法序列化，
/// 所以落库只存 `chat_id` + 会话本体；过期判定完全交给会话自带的绝对
/// 过期时间 `PendingActionSession::expires_at_unix_ms`（`0` = 未赋值，不过期）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PersistedSession {
    pub chat_id: i64,
    pub session: PendingActionSession,
}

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
    /// 可选 KV 后端（S-2）：`None` 时退化为纯内存（测试夹具用 `new()` 不受影响）。
    storage: Option<Arc<dyn StorageRepository>>,
}

impl PendingActionSessions {
    /// 纯内存会话表（无 storage 镜像）：测试夹具与无存储场景使用。
    pub fn new() -> Self {
        Self::default()
    }

    /// 带 storage 的会话表：内存快路径 + KV 镜像（`action_session:{uid}`）。
    pub fn with_storage(storage: Arc<dyn StorageRepository>) -> Self {
        Self { inner: DashMap::new(), storage: Some(storage) }
    }

    /// 当前绑定的 KV 后端（`None` = 纯内存）。
    pub fn storage(&self) -> Option<&Arc<dyn StorageRepository>> {
        self.storage.as_ref()
    }

    pub fn set(&self, uid: i64, chat_id: i64, session: PendingActionSession) {
        self.inner
            .insert(uid, StoredActionSession::new(chat_id, session));
    }

    pub fn get(&self, uid: i64) -> Option<StoredActionSession> {
        self.inner.get(&uid).map(|r| r.clone())
    }

    /// 只消费内存。带 KV 的读侧请用 `take_or_load`（miss 回源 + 清 KV 副本）。
    pub fn take(&self, uid: i64) -> Option<StoredActionSession> {
        self.inner.remove(&uid).map(|(_, v)| v)
    }

    /// 只删内存。带 KV 的调用点请用 `remove_persisted`。
    pub fn remove(&self, uid: i64) {
        self.inner.remove(&uid);
    }

    /// 只更新内存；需要同时刷新 KV 镜像时，调用点自己再 `.await persist(uid)`
    /// （本函数保持 sync 签名，既有同步调用点不受影响）。
    pub fn set_session(&self, uid: i64, mut stored: StoredActionSession) {
        stored.created_at = Instant::now();
        self.inner.insert(uid, stored);
    }

    /// 只清内存过期项。KV 侧不删（靠 `expires_at_unix_ms` 判定），
    /// 因为进程内单调时钟 `created_at` 跨进程/跨节点没有可比性。
    pub fn prune(&self, ttl: std::time::Duration) {
        self.inner.retain(|_, v| !v.is_expired(ttl));
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// 把该 uid 的会话镜像到 storage KV（`action_session:{uid}`）。
    ///
    /// 只写不报错：持久化是"尽力而为"的增强，失败不影响进程内会话继续工作，
    /// 因此返回 `bool`（`true` = 已写入）而不抛 `Result`，调用点可以 `let _ =` 忽略。
    pub async fn persist(&self, uid: i64) -> bool {
        let Some(storage) = self.storage.as_ref() else {
            return false;
        };
        let Some(stored) = self.get(uid) else {
            return false;
        };
        let record = PersistedSession {
            chat_id: stored.chat_id,
            session: stored.session,
        };
        let Ok(value) = serde_json::to_value(&record) else {
            return false;
        };
        match storage.put_setting(&session_storage_key(uid), &value).await {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!("persist action session failed: uid={uid} err={err}");
                false
            }
        }
    }

    /// 从 storage KV 读回该 uid 的会话（绕过内存），过期/损坏一律视为无会话。
    async fn load_from_storage(&self, storage: &dyn StorageRepository, uid: i64) -> Option<StoredActionSession> {
        let key = session_storage_key(uid);
        let value = match storage.get_setting(&key).await {
            Ok(Some(v)) => v,
            Ok(None) => return None,
            Err(err) => {
                tracing::warn!("load action session failed: uid={uid} err={err}");
                return None;
            }
        };
        let record: PersistedSession = match serde_json::from_value(value) {
            Ok(r) => r,
            Err(err) => {
                tracing::warn!("decode action session failed: uid={uid} err={err}");
                return None;
            }
        };
        let stored = StoredActionSession::new(record.chat_id, record.session);
        // 过期判定只用会话自带的绝对时间：`created_at` 是进程内单调时钟，
        // 跨进程/跨节点没有可比性，hydrate 时重置为 `Instant::now()`。
        if stored.session_expired() {
            return None;
        }
        Some(stored)
    }

    /// 读侧快路径 + 回源：先查内存，miss 时读 KV 并回填内存。
    /// `storage` 为 `None`（纯内存实例）时不做任何 IO，退化为 `get`。
    pub async fn get_or_load(&self, storage: Option<&dyn StorageRepository>, uid: i64) -> Option<StoredActionSession> {
        if let Some(hit) = self.get(uid) {
            return Some(hit);
        }
        let storage = storage?;
        let stored = self.load_from_storage(storage, uid).await?;
        self.inner.insert(uid, stored.clone());
        Some(stored)
    }

    /// `take` 的快路径 + 回源：内存命中即消费；miss 时读 KV，命中则顺手清掉 KV 副本。
    pub async fn take_or_load(&self, storage: Option<&dyn StorageRepository>, uid: i64) -> Option<StoredActionSession> {
        if let Some(hit) = self.take(uid) {
            // 内存命中也是消费：KV 副本必须一起清，否则下一次 get_or_load 会把它读回来。
            if let Some(storage) = storage {
                forget_in_storage(storage, uid).await;
            } else if let Some(storage) = self.storage.clone() {
                forget_in_storage(storage.as_ref(), uid).await;
            }
            return Some(hit);
        }
        let storage = storage?;
        let stored = self.load_from_storage(storage, uid).await?;
        // 已消费：不回填内存，直接清掉 KV 里的副本。
        forget_in_storage(storage, uid).await;
        Some(stored)
    }

    /// 删除内存会话，并清掉 KV 里的副本（`remove` 的持久化版本）。
    pub async fn remove_persisted(&self, uid: i64) {
        self.remove(uid);
        if let Some(storage) = self.storage.clone() {
            forget_in_storage(storage.as_ref(), uid).await;
        }
    }
}

/// 清掉 KV 里的副本。`put_setting` 没有 delete 语义，这里写 `Value::Null`，
/// 反序列化成 `PersistedSession` 必然失败 → 读侧当作无会话（与
/// `features/ads/actions.rs` 的作废做法一致），避免重启后把已取消/已消费的
/// 会话又读回来。
async fn forget_in_storage(storage: &dyn StorageRepository, uid: i64) {
    let key = session_storage_key(uid);
    if let Err(err) = storage
        .put_setting(&key, &serde_json::Value::Null)
        .await
    {
        tracing::warn!("clear action session failed: uid={uid} err={err}");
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

    /// S-2：会话要能落到 storage KV（`action_session:{uid}`），并用
    /// `expires_at_unix_ms` 判定过期。`sousou-storage` 是 dev-dependency，
    /// 所以只在测试里用它的 `MemoryStorage` 当 KV 后端。
    #[tokio::test]
    async fn session_survives_restart_via_storage_kv() {
        let storage: Arc<dyn StorageRepository> = Arc::new(sousou_storage::MemoryStorage::new());
        let first = PendingActionSessions::with_storage(storage.clone());
        first.set(42, 99, sample_session());
        assert!(first.persist(42).await, "persist writes the KV record");

        // 进程重启/换节点：内存是空的，但 KV 里还在。
        let second = PendingActionSessions::with_storage(storage.clone());
        assert!(second.is_empty());
        let loaded = second.get_or_load(Some(storage.as_ref()), 42).await.unwrap();
        assert_eq!(loaded.chat_id, 99);
        assert_eq!(loaded.session.prompt_message_id, 12);
        assert_eq!(loaded.session.step, "withdraw_request");
        assert!(second.get(42).is_some(), "回源结果回填内存快路径");

        // take_or_load 消费后 KV 副本被清掉。
        let taken = second.take_or_load(Some(storage.as_ref()), 42).await.unwrap();
        assert_eq!(taken.session.step, "withdraw_request");
        let third = PendingActionSessions::with_storage(storage.clone());
        assert!(third.get_or_load(Some(storage.as_ref()), 42).await.is_none());
    }

    /// S-2：KV 里绝对过期时间已过的会话不得再被读回来。
    #[tokio::test]
    async fn storage_kv_respects_absolute_expiry() {
        let storage: Arc<dyn StorageRepository> = Arc::new(sousou_storage::MemoryStorage::new());
        let mut expired = sample_session();
        expired.expires_at_unix_ms = 1; // 1970 年，早已过期
        let writer = PendingActionSessions::with_storage(storage.clone());
        writer.set(7, 8, expired);
        assert!(writer.persist(7).await);

        let reader = PendingActionSessions::with_storage(storage.clone());
        assert!(reader.get_or_load(Some(storage.as_ref()), 7).await.is_none());
        assert!(reader.is_empty());
    }

    /// `new()`（无 storage）保持纯内存：`persist` / 回源都退化为 no-op。
    #[tokio::test]
    async fn memory_only_sessions_never_touch_storage() {
        let sessions = PendingActionSessions::new();
        assert!(sessions.storage().is_none());
        sessions.set(1, 2, sample_session());
        assert!(!sessions.persist(1).await);
        assert!(sessions.get_or_load(None, 1).await.is_some());
        assert!(sessions.get_or_load(None, 404).await.is_none());
    }
}
