//! MTProto 账号池本体：`MtprotoAccountPool`（Channel 2 相似频道裂变 + Channel 3 私密群 resident 池）
//! 与租约编排（`acquire_lease*` / `release_lease` / 租约记账 helper）。
//!
//! 2026-12-27 按概念拆分（docs/code-quality-standard.md §5.3 T1：一个文件里多个可独立命名的概念）：
//! - `mtproto_roles`：角色概念（`ROLE_*` / `AccountRole` / `normalize_account_roles` / `account_has_role`）；
//! - `mtproto_leases`：租约数据结构（`AccountLease` / `ActiveMtprotoSlot` / `ActiveLease`）；
//! - `mtproto_update`：C-1 实时 update 消费链路（删除/编辑 → 增量同步缓冲）。
//!
//! 三个子模块的 `pub` 项都在下面 `pub use` 转出，**对外路径保持不变**
//! （`sousou_crawler::mtproto_pool::*` 与 `sousou_crawler::*` 的 re-export 都不用改）。
// 注意：这里只写 `pub use`，不要再写同名私有 `use`（私有 use 会遮蔽 pub use → E0603）。

mod mtproto_leases;
mod mtproto_roles;
mod mtproto_update;

pub use mtproto_leases::{AccountLease, ActiveMtprotoSlot};
pub use mtproto_roles::{ROLE_EXECUTOR, ROLE_EXECUTOR_RESERVED, ROLE_RESIDENT, ROLE_SIMILAR, AccountRole, normalize_account_roles};

use chrono::{Duration, Utc};
use grammers_client::Client;
use grammers_mtsender::{InvocationError, SenderPool};
use grammers_session::storages::MemorySession;
use grammers_session::types::{DcOption, PeerId, PeerInfo, UpdatesState};
use grammers_session::SessionData;
use grammers_tl_types as tl;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use sousou_core::*;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tracing::{info, warn};

// 子模块的私有 helper：注意 `AccountLease` / `ActiveMtprotoSlot` / `AccountRole` /
// `normalize_account_roles` 已经由上面的 `pub use` 引入本模块作用域，这里**不能**再
// 用同名私有 `use`（会遮蔽 pub use → E0603）。
use mtproto_leases::{commit_lease, extract_usernames_from_tl_chats, slot_is_leaseable};
use mtproto_update::spawn_update_listener;

#[derive(Serialize, Deserialize)]
struct PersistedSessionJson {
    home_dc: i32,
    #[serde(default)]
    dc_options: HashMap<i32, DcOption>,
    #[serde(default)]
    peer_infos: HashMap<PeerId, PeerInfo>,
    #[serde(default)]
    updates_state: UpdatesState,
}

/// A channel's recommendations are looked up at most once per this window.
/// （`SIMILAR_CALL_SPACING` 只给 slot 判定用，已随 `slot_is_leaseable` 搬去 `mtproto_leases`。）
const SIMILAR_REFRESH: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

/// Manages Channel 2 (MTProto joinless public enrichment + `getChannelRecommendations` fission)
/// and Channel 3 (`<450` watermark private group resident pool with automatic dead-group eviction).
pub struct MtprotoAccountPool {
    api_id: i32,
    private_group_limit: i32,
    slots: RwLock<Vec<Arc<RwLock<ActiveMtprotoSlot>>>>,
    rr_cursor: AtomicUsize,
    storage: Arc<dyn StorageRepository>,
    similar_daily_cap: u32,
    /// 节点身份：共享 RateLimitBudget 的租约持有者标识。
    node_id: String,
    /// 跨节点账号租约有效期（秒）；节点崩溃后其他节点到期可接管。
    account_lease_secs: i64,
    /// 四种角色租约释放后的冷却秒数（`AppConfig.crawler_*_cooldown_secs`）。
    cooldown_executor_secs: i64,
    cooldown_executor_reserved_secs: i64,
    cooldown_resident_secs: i64,
    cooldown_similar_secs: i64,
    /// Channels whose recommendations were fetched recently (username -> when).
    similar_done: dashmap::DashMap<String, std::time::Instant>,
}

/// 协议号共享预算键（与账号 id 一一对应）。
pub fn account_budget_key(account_id: &str) -> String {
    format!("mtproto:account:{account_id}")
}

impl MtprotoAccountPool {
    pub async fn initialize(config: &AppConfig, storage: Arc<dyn StorageRepository>) -> Arc<Self> {
        let pool = Arc::new(Self {
            api_id: config.tg_api_id,
            private_group_limit: config.crawler_private_group_limit,
            slots: RwLock::new(Vec::new()),
            rr_cursor: AtomicUsize::new(0),
            storage,
            similar_daily_cap: config.crawler_similar_daily_cap,
            node_id: sousou_core::collector_node_id(),
            account_lease_secs: config.mtproto_account_lease_secs,
            cooldown_executor_secs: config.crawler_executor_cooldown_secs,
            cooldown_executor_reserved_secs: config.crawler_executor_reserved_cooldown_secs,
            cooldown_resident_secs: config.crawler_resident_cooldown_secs,
            cooldown_similar_secs: config.crawler_similar_cooldown_secs,
            similar_done: dashmap::DashMap::new(),
        });
        if config.tg_api_id > 0 && !config.tg_sessions_json.trim().is_empty() {
            // One exported session object, or an array of them.
            let parsed: Vec<serde_json::Value> = match serde_json::from_str::<serde_json::Value>(&config.tg_sessions_json) {
                Ok(serde_json::Value::Array(items)) => items,
                Ok(v) => vec![v],
                Err(e) => {
                    warn!("TG_SESSIONS_JSON is not valid JSON: {e}");
                    Vec::new()
                }
            };
            for (i, value) in parsed.into_iter().enumerate() {
                match serde_json::from_value::<PersistedSessionJson>(value) {
                    Ok(session) => {
                        if let Err(e) = pool.load_session(session, format!("env_{}", i + 1), "TG_SESSIONS_JSON".into()).await {
                            warn!("could not load MTProto session #{} from TG_SESSIONS_JSON: {e}", i + 1);
                        }
                    }
                    Err(e) => warn!("TG_SESSIONS_JSON entry #{} is not an exported session: {e}", i + 1),
                }
            }
        }
        if config.tg_api_id > 0
            && Path::new(&config.tg_sessions_dir).exists()
            && let Ok(entries) = std::fs::read_dir(&config.tg_sessions_dir)
        {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("json") {
                    let _ = pool.load_session_file(&path).await;
                }
            }
        }
        pool
    }
    pub async fn load_session_file(&self, path: &Path) -> Result<()> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| SousouError::Crawler(format!("read session json failed: {e}")))?;
        let parsed: PersistedSessionJson = serde_json::from_str(&raw)
            .map_err(|e| SousouError::Crawler(format!("parse session json failed: {e}")))?;
        let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("mtproto_0").to_string();
        self.load_session(parsed, id, path.display().to_string()).await
    }
    async fn load_session(&self, parsed: PersistedSessionJson, id: String, source: String) -> Result<()> {
        if !parsed.dc_options.values().any(|dc| dc.auth_key.is_some()) {
            return Err(SousouError::Crawler(format!("session '{id}' has no auth key: export it again with mtproto-login")));
        }
        let session_data = SessionData {
            home_dc: parsed.home_dc,
            dc_options: if parsed.dc_options.is_empty() {
                HashMap::new()
            } else {
                parsed.dc_options
            },
            peer_infos: parsed.peer_infos,
            updates_state: parsed.updates_state,
        };
        let mem_session = Arc::new(MemorySession::default());
        let _ = session_data.import_to(mem_session.as_ref()).await;
        let session_handle = mem_session.clone();
        let sender_pool = SenderPool::new(mem_session, self.api_id);
        let client = Client::new(sender_pool.handle);
        let updates_rx = sender_pool.updates;
        tokio::spawn(sender_pool.runner.run());
        // C-1：消费 MTProto 实时 update 流（删除 → 增量同步删除缓冲；编辑 → 该主体刷新入队）。
        // 链路本体在 `mtproto_update`（子模块），这里只挂一次任务。
        spawn_update_listener(client.clone(), session_handle, self.storage.clone(), updates_rx);
        let mut meta = self
            .storage
            .list_crawler_accounts()
            .await
            .ok()
            .and_then(|rows| rows.into_iter().find(|a| a.id == id))
            .unwrap_or_else(|| CrawlerAccount {
                id: id.clone(),
                phone_masked: format!("session:{id}"),
                session_path: source.clone(),
                proxy_url: None,
                status: "healthy".to_string(),
                flood_wait_until: None,
                joined_groups_count: 0,
                daily_joins: 0,
                total_crawled: 0,
                health_score: 100.0,
                roles: default_crawler_roles(),
                cooldown_until: None,
            });
        meta.id = id.clone();
        meta.session_path = source;
        if meta.roles.is_empty() {
            meta.roles = default_crawler_roles();
        }
        let _ = self.storage.upsert_crawler_account(&meta).await;
        self.slots
            .write()
            .push(Arc::new(RwLock::new(ActiveMtprotoSlot {
                meta,
                client: client.clone(),
                counters_day: Utc::now().date_naive(),
                similar_calls_today: 0,
                last_similar_at: None,
                active_lease: None,
            })));
        info!("Loaded MTProto crawler session '{}'", id);
        Ok(())
    }
    pub fn active_count(&self) -> usize {
        self.slots.read().len()
    }
    fn cooldown_secs_for(&self, role: AccountRole) -> i64 {
        match role {
            AccountRole::Executor => self.cooldown_executor_secs,
            AccountRole::ExecutorReserved => self.cooldown_executor_reserved_secs,
            AccountRole::Resident => self.cooldown_resident_secs,
            AccountRole::Similar => self.cooldown_similar_secs,
        }
    }

    /// 统一租约获取：按 `roles` 顺序优先匹配；同一账号跨节点同一时间最多一个租约。
    /// 共享 RateLimitBudget 负责跨节点互斥、cooldown / flood wait 与 same-role 日配额计数；
    /// `interactive=true` 可越过主动冷却（但不可越过 flood_wait / banned / 已被其他节点持有）。
    async fn acquire_lease_filtered(
        &self,
        roles: &[AccountRole],
        interactive: bool,
        only_account: Option<&str>,
    ) -> Option<AccountLease> {
        let slot_arcs: Vec<Arc<RwLock<ActiveMtprotoSlot>>> =
            self.slots.read().iter().cloned().collect();
        if slot_arcs.is_empty() || roles.is_empty() {
            return None;
        }
        let now = Utc::now();
        let today = now.date_naive();
        self.refresh_slots_from_shared(&slot_arcs, today).await;
        let len = slot_arcs.len();
        let start = self.rr_cursor.fetch_add(1, Ordering::Relaxed);
        for role in roles {
            for offset in 0..len {
                let slot_arc = &slot_arcs[(start + offset) % len];
                // 单 slot 判定在写锁内完成并 clone 出 (账号 id, client)，锁在判定后即释放。
                let Some((account_id, client)) = ({
                    let mut slot = slot_arc.write();
                    slot_is_leaseable(
                        &mut slot,
                        *role,
                        interactive,
                        only_account,
                        now,
                        self.similar_daily_cap,
                        self.private_group_limit,
                    )
                }) else {
                    continue;
                };
                let key = account_budget_key(&account_id);
                let lease_until = now + Duration::seconds(self.account_lease_secs.max(15));
                let Some(mut budget) = self
                    .storage
                    .try_claim_rate_limit_budget(&key, &self.node_id, lease_until, now)
                    .await
                    .ok()
                    .flatten()
                else {
                    continue;
                };
                if *role == AccountRole::Similar {
                    let next = if budget.window_day == Some(today) {
                        budget.window_count.max(0)
                    } else {
                        0
                    } + 1;
                    budget.window_day = Some(today);
                    budget.window_count = next;
                    budget.last_used_at = Some(now);
                    let _ = self
                        .storage
                        .update_rate_limit_budget_usage(&budget, &self.node_id)
                        .await;
                }
                {
                    let mut slot = slot_arc.write();
                    commit_lease(&mut slot, *role, interactive, &budget, now);
                }
                return Some(AccountLease {
                    account_id,
                    role: *role,
                    interactive,
                    client,
                });
            }
        }
        None
    }

    /// 把共享存储里的账号 / 预算事实刷进各 slot 的内存副本。
    /// 其他节点写入的冷却/flood/计数必须以存储为准，不能只信本进程内存。
    async fn refresh_slots_from_shared(
        &self,
        slot_arcs: &[Arc<RwLock<ActiveMtprotoSlot>>],
        today: chrono::NaiveDate,
    ) {
        let accounts: HashMap<String, CrawlerAccount> = self
            .storage
            .list_crawler_accounts()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|a| (a.id.clone(), a))
            .collect();
        let budgets: HashMap<String, RateLimitBudget> = self
            .storage
            .list_rate_limit_budgets()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|b| (b.key.clone(), b))
            .collect();
        for slot_arc in slot_arcs {
            let mut slot = slot_arc.write();
            let id = slot.meta.id.clone();
            slot.roll_day();
            if let Some(fresh) = accounts.get(&id) {
                slot.meta.status = fresh.status.clone();
                slot.meta.flood_wait_until = fresh.flood_wait_until;
                slot.meta.cooldown_until = fresh.cooldown_until;
                slot.meta.joined_groups_count = fresh.joined_groups_count;
                slot.meta.daily_joins = fresh.daily_joins;
                slot.meta.total_crawled = fresh.total_crawled;
                slot.meta.roles = fresh.roles.clone();
            }
            if let Some(budget) = budgets.get(&account_budget_key(&id)) {
                if !budget.status.is_empty() {
                    slot.meta.status = budget.status.clone();
                }
                slot.meta.cooldown_until = budget.cooldown_until;
                slot.meta.flood_wait_until = budget.flood_wait_until;
                slot.similar_calls_today = if budget.window_day == Some(today) {
                    budget.window_count.max(0) as u32
                } else {
                    0
                };
                slot.last_similar_at = budget.last_used_at;
            }
        }
    }

    /// 统一租约获取（共享 RateLimitBudget 版本）。
    pub async fn acquire_lease(&self, roles: &[AccountRole], interactive: bool) -> Option<AccountLease> {
        self.acquire_lease_filtered(roles, interactive, None).await
    }

    /// 用户搜索关键词（交互）优先用 executor_reserved 空闲账号，其次任意空闲 executor；
    /// 后台关键词回填只能用普通 executor，不能抢预留账号。
    pub async fn acquire_executor_lease(&self, interactive: bool) -> Option<AccountLease> {
        if interactive {
            self.acquire_lease(&[AccountRole::ExecutorReserved, AccountRole::Executor], true)
                .await
        } else {
            self.acquire_lease(&[AccountRole::Executor], false).await
        }
    }

    /// 渠道绑定指定账号时使用：只从该账号获取 executor 租约，不借用其他账号。
    pub async fn acquire_executor_lease_for(
        &self,
        account_id: &str,
        interactive: bool,
    ) -> Option<AccountLease> {
        let roles: &[AccountRole] = if interactive {
            &[AccountRole::ExecutorReserved, AccountRole::Executor]
        } else {
            &[AccountRole::Executor]
        };
        self.acquire_lease_filtered(roles, interactive, Some(account_id))
            .await
    }

    /// 释放租约：清除占用、记录成功计数并按角色写入主动冷却（共享 RateLimitBudget 同步释放）。
    pub async fn release_lease(&self, lease: AccountLease, success: bool) {
        let slot_arc = {
            let slots = self.slots.read();
            slots
                .iter()
                .find(|s| s.read().meta.id == lease.account_id)
                .cloned()
        };
        let Some(slot_arc) = slot_arc else {
            return;
        };
        let now = Utc::now();
        let (meta, window_day, window_count, last_used_at) = {
            let mut slot = slot_arc.write();
            slot.active_lease = None;
            if success {
                slot.meta.total_crawled += 1;
            }
            let secs = self.cooldown_secs_for(lease.role);
            slot.meta.cooldown_until = if secs > 0 {
                Some(now + Duration::seconds(secs))
            } else {
                None
            };
            let window_day = (slot.similar_calls_today > 0).then_some(slot.counters_day);
            (
                slot.meta.clone(),
                window_day,
                slot.similar_calls_today as i32,
                slot.last_similar_at,
            )
        };
        let budget = RateLimitBudget {
            key: account_budget_key(&lease.account_id),
            owner: None,
            lease_until: None,
            status: meta.status.clone(),
            cooldown_until: meta.cooldown_until,
            flood_wait_until: meta.flood_wait_until,
            window_day,
            window_count,
            last_used_at,
            updated_at: Some(now),
        };
        let _ = self
            .storage
            .release_rate_limit_budget(&budget, &self.node_id)
            .await;
        let _ = self.storage.upsert_crawler_account(&meta).await;
    }
    pub(crate) fn handle_invocation_error(&self, account_id: &str, err: &InvocationError) {
        let slots = self.slots.read();
        for slot_arc in slots.iter() {
            let mut s = slot_arc.write();
            if s.meta.id == account_id {
                if let InvocationError::Rpc(rpc) = err {
                    // FLOOD_WAIT_X and FLOOD_PREMIUM_WAIT_X both mean "wait X seconds".
                    if rpc.name == "FLOOD_WAIT" || rpc.name == "FLOOD_PREMIUM_WAIT" {
                        let wait_secs = rpc.value.unwrap_or(60) as i64;
                        warn!(
                            "Account {} hit FLOOD_WAIT_{}s; backing off automatically",
                            account_id, wait_secs
                        );
                        s.meta.status = "flood_wait".to_string();
                        s.meta.flood_wait_until = Some(Utc::now() + Duration::seconds(wait_secs + 5));
                        s.meta.health_score = (s.meta.health_score - 5.0).max(10.0);
                    } else if rpc.name.contains("BANNED") || rpc.name.contains("DEACTIVATED") {
                        s.meta.status = "banned".to_string();
                        s.meta.health_score = 0.0;
                    }
                }
                let meta_clone = s.meta.clone();
                let budget_key = account_budget_key(account_id);
                let budget_status = s.meta.status.clone();
                let budget_cooldown = s.meta.cooldown_until;
                let budget_flood = s.meta.flood_wait_until;
                let store = self.storage.clone();
                tokio::spawn(async move {
                    let _ = store.upsert_crawler_account(&meta_clone).await;
                    let _ = store
                        .update_rate_limit_budget_limits(
                            &budget_key,
                            &budget_status,
                            budget_cooldown,
                            budget_flood,
                        )
                        .await;
                });
                break;
            }
        }
    }

    /// Channel 2: Invokes Telegram's native `channels.getChannelRecommendations` API
    /// to discover 10~50 topically similar channels without joining.
    /// 后台/管理端修改账号角色（写入内存账号并持久化）。
    pub async fn set_account_roles(
        &self,
        account_id: &str,
        raw_roles: &[String],
    ) -> Option<CrawlerAccount> {
        let roles = normalize_account_roles(raw_roles);
        let slot_arc = {
            let slots = self.slots.read();
            slots.iter().find(|s| s.read().meta.id == account_id).cloned()
        }?;
        let meta = {
            let mut slot = slot_arc.write();
            slot.meta.roles = roles;
            slot.meta.clone()
        };
        let _ = self.storage.upsert_crawler_account(&meta).await;
        Some(meta)
    }
    pub async fn fetch_similar_channel_usernames(&self, username: &str) -> Vec<String> {
        let key = username.to_ascii_lowercase();
        if self.similar_done.get(&key).is_some_and(|t| t.elapsed() < SIMILAR_REFRESH) {
            return Vec::new();
        }
        let Some(lease) = self.acquire_lease(&[AccountRole::Similar], false).await else {
            return Vec::new();
        };
        self.similar_done.insert(key, std::time::Instant::now());
        let acc_id = lease.account_id.clone();
        let client = lease.client.clone();
        // 上面两行先 clone 出来：`release_lease(lease, ..)` 要在用完之后才拿走 lease。
        let (out, ok) = async {
            let resolved = match client.resolve_username(username).await {
                Ok(Some(peer)) => peer,
                Ok(None) => return (Vec::new(), true),
                Err(e) => {
                    self.handle_invocation_error(&acc_id, &e);
                    return (Vec::new(), false);
                }
            };
            let grammers_client::peer::Peer::Channel(chan) = resolved else { return (Vec::new(), true); };
            let input_channel = tl::enums::InputChannel::Channel(tl::types::InputChannel { channel_id: chan.raw.id, access_hash: chan.raw.access_hash.unwrap_or(0) });
            let req = tl::functions::channels::GetChannelRecommendations { channel: Some(input_channel) };
            match client.invoke(&req).await {
                Ok(tl::enums::messages::Chats::Chats(chats)) => {
                    (extract_usernames_from_tl_chats(&chats.chats), true)
                }
                Ok(tl::enums::messages::Chats::Slice(slice)) => (extract_usernames_from_tl_chats(&slice.chats), true),
                Err(e) => {
                    self.handle_invocation_error(&acc_id, &e);
                    (Vec::new(), false)
                }
            }
        }
        .await;
        self.release_lease(lease, ok).await;
        out
    }
    /// Channel 3: Joins a private `+invite` group only when an account has free `<450` quota.
    pub async fn try_join_private_invite(&self, invite_hash: &str) -> Result<Option<(String, TgPeer)>> {
        let Some(lease) = self.acquire_lease(&[AccountRole::Resident], false).await else {
            return Ok(None);
        };
        let acc_id = lease.account_id.clone();
        let client = lease.client.clone();
        let invite_link = format!("https://t.me/+{invite_hash}");
        let (out, ok) = match client.accept_invite_link(&invite_link).await {
            Ok(Some(peer)) => {
                let (id, title, ptype) = match &peer {
                    grammers_client::peer::Peer::Channel(c) => (c.raw.id, c.title().to_string(), "group".to_string()),
                    grammers_client::peer::Peer::Group(g) => (g.id().bare_id().unwrap_or(0), g.title().unwrap_or("Private Group").to_string(), "group".to_string()),
                    grammers_client::peer::Peer::User(u) => (u.id().bare_id().unwrap_or(0), u.full_name(), "channel".to_string()),
                    other => (other.id().bare_id().unwrap_or(0), other.name().unwrap_or("Community").to_string(), "forum".to_string()),
                };
                let tg_peer = TgPeer {
                    id: -id.abs(), username: None, invite_hash: Some(invite_hash.to_string()),
                    peer_type: ptype, title, about: String::new(),
                    member_count: 0, online_count: 0, avg_views: 0.0, active_posters_ratio: 0.0,
                    tgcred_score: 0.15, quality_score: 0.5, impersonation_risk: false, is_nsfw: false, simhash: 0,
                    status: PEER_STATUS_INDEXED.to_string(), tier: "E".to_string(), tier_since: Some(chrono::Utc::now()),
                    resident_account_id: Some(acc_id.clone()), last_crawled_msg_id: 0,
                    last_message_at: Some(Utc::now()), updated_at: Utc::now(),
                };
                (Ok(Some((acc_id.clone(), tg_peer))), true)
            }
            Ok(None) => (Ok(None), true),
            Err(e) => {
                self.handle_invocation_error(&acc_id, &e);
                (Ok(None), false)
            }
        };
        self.release_lease(lease, ok).await;
        out
    }
    /// Reclaims `<500` group slots by automatically leaving dead private groups inactive for N days.
    pub async fn evict_dead_resident_groups(&self, inactive_days: i64) -> Result<usize> {
        let stale = self.storage.find_stale_resident_peers(inactive_days).await?;
        let mut evicted = 0usize;
        for mut peer in stale {
            if let Some(acc_id) = peer.resident_account_id.take() {
                peer.status = PEER_STATUS_HIDDEN.to_string();
                let _ = self.storage.upsert_peer(&peer).await;
                let slots = self.slots.read();
                for s in slots.iter() {
                    let mut guard = s.write();
                    if guard.meta.id == acc_id && guard.meta.joined_groups_count > 0 {
                        guard.meta.joined_groups_count -= 1;
                    }
                }
                evicted += 1;
            }
        }
        Ok(evicted)
    }
}
