use chrono::{Duration, Utc};
use grammers_client::Client;
use grammers_mtsender::{InvocationError, SenderPool};
use grammers_session::storages::MemorySession;
use grammers_session::types::{DcOption, PeerId, PeerInfo, UpdatesState};
use grammers_session::updates::UpdatesLike;
use grammers_session::SessionData;
use grammers_tl_types as tl;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use sousou_core::*;
use std::collections::HashMap;
use std::path::Path;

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
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::{info, warn};

pub const ROLE_RESIDENT: &str = "resident";
pub const ROLE_SIMILAR: &str = "similar";
pub const ROLE_LISTENER: &str = "listener";
pub const ROLE_EXECUTOR: &str = "executor";
pub const ROLE_EXECUTOR_RESERVED: &str = "executor_reserved";

/// 协议号角色：同一账号池按角色与租约分派，同一时刻最多持有一个租约。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountRole {
    Resident,
    Similar,
    Listener,
    Executor,
    ExecutorReserved,
}

impl AccountRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Resident => ROLE_RESIDENT,
            Self::Similar => ROLE_SIMILAR,
            Self::Listener => ROLE_LISTENER,
            Self::Executor => ROLE_EXECUTOR,
            Self::ExecutorReserved => ROLE_EXECUTOR_RESERVED,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            ROLE_RESIDENT => Some(Self::Resident),
            ROLE_SIMILAR => Some(Self::Similar),
            ROLE_LISTENER => Some(Self::Listener),
            ROLE_EXECUTOR => Some(Self::Executor),
            ROLE_EXECUTOR_RESERVED => Some(Self::ExecutorReserved),
            _ => None,
        }
    }
}

pub fn normalize_account_roles(raw_roles: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in raw_roles {
        if let Some(role) = AccountRole::parse(raw) {
            let s = role.as_str().to_string();
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    if out.is_empty() {
        default_crawler_roles()
    } else {
        out
    }
}
fn account_has_role(account: &CrawlerAccount, role: AccountRole) -> bool {
    if account.roles.is_empty() {
        // 历史账号默认只服务采集/相似频道，不影响旧视频采集链路。
        return matches!(role, AccountRole::Resident | AccountRole::Similar);
    }
    account
        .roles
        .iter()
        .any(|r| r.eq_ignore_ascii_case(role.as_str()))
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
struct ActiveLease {
    role: AccountRole,
    interactive: bool,
}

/// 一次协议号租约：调用方持有时该账号不会再被分配给其他任务；调用结束必须 release_lease。
pub struct AccountLease {
    pub account_id: String,
    pub role: AccountRole,
    pub interactive: bool,
    pub client: Client,
}

pub struct ActiveMtprotoSlot {
    pub meta: CrawlerAccount,
    pub client: Client,
    /// UTC day the daily counters below belong to; they reset when the day changes.
    counters_day: chrono::NaiveDate,
    similar_calls_today: u32,
    last_similar_call: Option<std::time::Instant>,
    active_lease: Option<ActiveLease>,
}

impl ActiveMtprotoSlot {
    fn roll_day(&mut self) {
        let today = Utc::now().date_naive();
        if self.counters_day != today {
            self.counters_day = today;
            self.similar_calls_today = 0;
            self.meta.daily_joins = 0;
        }
    }
}

/// Minimum spacing between two similar-channel lookups on one account.
const SIMILAR_CALL_SPACING: std::time::Duration = std::time::Duration::from_secs(20);
/// A channel's recommendations are looked up at most once per this window.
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
    /// Channels whose recommendations were fetched recently (username -> when).
    similar_done: dashmap::DashMap<String, std::time::Instant>,
    /// 尚未启动监听流的账号对应的更新接收端（角色随后被改为 listener 时再启动）。
    listener_receivers: RwLock<HashMap<String, mpsc::Receiver<UpdatesLike>>>,
    /// listener 监听任务开关：移出 listener 角色时置 false，任务保留但不再入队。
    listener_flags: dashmap::DashMap<String, Arc<AtomicBool>>,
}

impl MtprotoAccountPool {
    pub async fn initialize(config: &AppConfig, storage: Arc<dyn StorageRepository>) -> Arc<Self> {
        let pool = Arc::new(Self {
            api_id: config.tg_api_id,
            private_group_limit: config.crawler_private_group_limit,
            slots: RwLock::new(Vec::new()),
            rr_cursor: AtomicUsize::new(0),
            storage,
            similar_daily_cap: std::env::var("CRAWLER_SIMILAR_DAILY_CAP")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(200),
            similar_done: dashmap::DashMap::new(),
            listener_receivers: RwLock::new(HashMap::new()),
            listener_flags: dashmap::DashMap::new(),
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
        if config.tg_api_id > 0 && Path::new(&config.tg_sessions_dir).exists() {
            if let Ok(entries) = std::fs::read_dir(&config.tg_sessions_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|s| s.to_str()) == Some("json") {
                        let _ = pool.load_session_file(&path).await;
                    }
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
        let mut session_data = SessionData::default();
        session_data.home_dc = parsed.home_dc;
        if !parsed.dc_options.is_empty() {
            session_data.dc_options = parsed.dc_options;
        }
        session_data.peer_infos = parsed.peer_infos;
        session_data.updates_state = parsed.updates_state;

        let mem_session = Arc::new(MemorySession::default());
        let _ = session_data.import_to(mem_session.as_ref()).await;

        let sender_pool = SenderPool::new(mem_session, self.api_id);
        let client = Client::new(sender_pool.handle);
        let updates_rx = sender_pool.updates;
        tokio::spawn(sender_pool.runner.run());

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
        let is_listener = account_has_role(&meta, AccountRole::Listener);
        let _ = self.storage.upsert_crawler_account(&meta).await;
        self.slots
            .write()
            .push(Arc::new(RwLock::new(ActiveMtprotoSlot {
                meta,
                client: client.clone(),
                counters_day: Utc::now().date_naive(),
                similar_calls_today: 0,
                last_similar_call: None,
                active_lease: None,
            })));
        if is_listener {
            self.listener_receivers.write().insert(id.clone(), updates_rx);
            self.ensure_listener_stream(&id);
        }
        info!("Loaded MTProto crawler session '{}'", id);
        Ok(())
    }

    pub fn active_count(&self) -> usize {
        self.slots.read().len()
    }

    fn cooldown_secs_for(role: AccountRole) -> i64 {
        let (key, default) = match role {
            AccountRole::Executor => ("CRAWLER_EXECUTOR_COOLDOWN_SECS", 5),
            AccountRole::ExecutorReserved => ("CRAWLER_EXECUTOR_RESERVED_COOLDOWN_SECS", 2),
            AccountRole::Listener => ("CRAWLER_LISTENER_COOLDOWN_SECS", 0),
            AccountRole::Resident => ("CRAWLER_RESIDENT_COOLDOWN_SECS", 0),
            AccountRole::Similar => ("CRAWLER_SIMILAR_COOLDOWN_SECS", 0),
        };
        std::env::var(key)
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(default)
            .max(0)
    }

    /// 统一租约获取：按 `roles` 顺序优先匹配；同一账号同一时间最多一个租约。
    /// - 必须 healthy 且不在 flood_wait；`flood_wait` 是平台硬限制，交互任务也不能越过。
    /// - `interactive=true` 可越过主动冷却 `cooldown_until`（用户搜索预留账号/空闲账号优先）；
    ///   `interactive=false` 的后台任务必须等主动冷却结束。
    /// - Similar 仍保留 20s 调用间距与每日上限；Resident 仍保留私人群数量/每日入群次数上限。
    pub fn acquire_lease(&self, roles: &[AccountRole], interactive: bool) -> Option<AccountLease> {
        let slots = self.slots.read();
        if slots.is_empty() || roles.is_empty() {
            return None;
        }
        let now = Utc::now();
        let len = slots.len();
        let start = self.rr_cursor.fetch_add(1, Ordering::Relaxed);
        for role in roles {
            for offset in 0..len {
                let slot_arc = &slots[(start + offset) % len];
                let mut slot = slot_arc.write();
                slot.roll_day();
                if slot.active_lease.is_some() {
                    continue;
                }
                if slot.meta.status == "flood_wait"
                    && slot.meta.flood_wait_until.map(|u| now >= u).unwrap_or(true)
                {
                    slot.meta.status = "healthy".to_string();
                    slot.meta.flood_wait_until = None;
                }
                if slot.meta.status != "healthy" {
                    continue;
                }
                if slot.meta.flood_wait_until.map(|u| now < u).unwrap_or(false) {
                    continue;
                }
                if !interactive
                    && slot
                        .meta
                        .cooldown_until
                        .map(|u| u > now)
                        .unwrap_or(false)
                {
                    continue;
                }
                if !account_has_role(&slot.meta, *role) {
                    continue;
                }
                match role {
                    AccountRole::Similar => {
                        let spaced = slot
                            .last_similar_call
                            .map(|t| t.elapsed() >= SIMILAR_CALL_SPACING)
                            .unwrap_or(true);
                        if !spaced || slot.similar_calls_today >= self.similar_daily_cap {
                            continue;
                        }
                        slot.similar_calls_today += 1;
                        slot.last_similar_call = Some(std::time::Instant::now());
                    }
                    AccountRole::Resident => {
                        if slot.meta.joined_groups_count >= self.private_group_limit
                            || slot.meta.daily_joins >= 15
                        {
                            continue;
                        }
                        slot.meta.joined_groups_count += 1;
                        slot.meta.daily_joins += 1;
                    }
                    _ => {}
                }
                // 交互任务可以借用 executor 角色；后台任务只能使用显式 executor 账号，
                // executor_reserved 账号仅作为交互搜索的预留池。
                slot.active_lease = Some(ActiveLease {
                    role: *role,
                    interactive,
                });
                return Some(AccountLease {
                    account_id: slot.meta.id.clone(),
                    role: *role,
                    interactive,
                    client: slot.client.clone(),
                });
            }
        }
        None
    }

    /// 用户搜索关键词（交互）优先用 executor_reserved 空闲账号，其次任意空闲 executor；
    /// 后台关键词回填只能用普通 executor，不能抢预留账号。
    pub fn acquire_executor_lease(&self, interactive: bool) -> Option<AccountLease> {
        if interactive {
            self.acquire_lease(&[AccountRole::ExecutorReserved, AccountRole::Executor], true)
        } else {
            self.acquire_lease(&[AccountRole::Executor], false)
        }
    }

    /// 搜索群监听账号（长期连接）：只分配给 listener 角色，不与执行/采集账号混用。
    pub fn acquire_listener_lease(&self) -> Option<AccountLease> {
        self.acquire_lease(&[AccountRole::Listener], false)
    }

    /// 渠道绑定指定账号时使用：只从该账号获取 executor 租约，不借用其他账号。
    pub fn acquire_executor_lease_for(&self, account_id: &str, interactive: bool) -> Option<AccountLease> {
        let slots = self.slots.read();
        let now = Utc::now();
        for slot_arc in slots.iter() {
            if slot_arc.read().meta.id != account_id {
                continue;
            }
            let mut slot = slot_arc.write();
            slot.roll_day();
            if slot.active_lease.is_some() {
                return None;
            }
            if slot.meta.status == "flood_wait"
                && slot.meta.flood_wait_until.map(|u| now >= u).unwrap_or(true)
            {
                slot.meta.status = "healthy".to_string();
                slot.meta.flood_wait_until = None;
            }
            if slot.meta.status != "healthy" {
                return None;
            }
            if slot.meta.flood_wait_until.map(|u| now < u).unwrap_or(false) {
                return None;
            }
            if !interactive
                && slot
                    .meta
                    .cooldown_until
                    .map(|u| u > now)
                    .unwrap_or(false)
            {
                return None;
            }
            let role = if interactive && account_has_role(&slot.meta, AccountRole::ExecutorReserved) {
                AccountRole::ExecutorReserved
            } else if account_has_role(&slot.meta, AccountRole::Executor) {
                AccountRole::Executor
            } else {
                return None;
            };
            slot.active_lease = Some(ActiveLease { role, interactive });
            return Some(AccountLease {
                account_id: slot.meta.id.clone(),
                role,
                interactive,
                client: slot.client.clone(),
            });
        }
        None
    }

    /// 释放租约：清除占用、记录成功计数并按角色写入主动冷却。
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
        let meta = {
            let mut slot = slot_arc.write();
            slot.active_lease = None;
            if success {
                slot.meta.total_crawled += 1;
            }
            let secs = Self::cooldown_secs_for(lease.role);
            slot.meta.cooldown_until = if secs > 0 {
                Some(Utc::now() + Duration::seconds(secs))
            } else {
                None
            };
            slot.meta.clone()
        };
        let _ = self.storage.upsert_crawler_account(&meta).await;
    }

    /// 后台/管理端修改账号角色（写入内存账号并持久化）。
    pub async fn set_account_roles(
        &self,
        account_id: &str,
        raw_roles: &[String],
    ) -> Option<CrawlerAccount> {
        let roles = normalize_account_roles(raw_roles);
        let slot_arc = {
            let slots = self.slots.read();
            let mut found = None;
            for s in slots.iter() {
                if s.read().meta.id == account_id {
                    found = Some(s.clone());
                    break;
                }
            }
            found
        }?;
        let meta = {
            let mut slot = slot_arc.write();
            slot.meta.roles = roles;
            slot.meta.clone()
        };
        let _ = self.storage.upsert_crawler_account(&meta).await;
        let has_listener = account_has_role(&meta, AccountRole::Listener);
        if let Some(flag) = self.listener_flags.get(&meta.id) {
            flag.store(has_listener, Ordering::Relaxed);
        }
        if has_listener {
            let has_receiver = self.listener_receivers.read().contains_key(&meta.id);
            let running = self.listener_flags.contains_key(&meta.id);
            if has_receiver || running {
                self.ensure_listener_stream(&meta.id);
            } else {
                warn!(
                    "Account {} granted listener role; restart the service to start its update stream",
                    meta.id
                );
            }
        }
        Some(meta)
    }

    fn ensure_listener_stream(&self, account_id: &str) {
        let slot_arc = {
            let slots = self.slots.read();
            let mut found = None;
            for s in slots.iter() {
                if s.read().meta.id == account_id {
                    found = Some(s.clone());
                    break;
                }
            }
            found
        };
        let Some(slot_arc) = slot_arc else {
            return;
        };
        let (client, is_listener) = {
            let slot = slot_arc.read();
            (slot.client.clone(), account_has_role(&slot.meta, AccountRole::Listener))
        };
        if !is_listener {
            return;
        }
        let flag = self
            .listener_flags
            .entry(account_id.to_string())
            .or_insert_with(|| Arc::new(AtomicBool::new(true)))
            .clone();
        flag.store(true, Ordering::Relaxed);
        let Some(updates) = self.listener_receivers.write().remove(account_id) else {
            return;
        };
        let storage = self.storage.clone();
        let id = account_id.to_string();
        tokio::spawn(async move {
            run_listener_stream(client, updates, storage, id, flag).await;
        });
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
                let store = self.storage.clone();
                tokio::spawn(async move {
                    let _ = store.upsert_crawler_account(&meta_clone).await;
                });
                break;
            }
        }
    }

    /// Channel 2: Invokes Telegram's native `channels.getChannelRecommendations` API
    /// to discover 10~50 topically similar channels without joining.
    pub async fn fetch_similar_channel_usernames(&self, username: &str) -> Vec<String> {
        let key = username.to_ascii_lowercase();
        if self
            .similar_done
            .get(&key)
            .map(|t| t.elapsed() < SIMILAR_REFRESH)
            .unwrap_or(false)
        {
            return Vec::new();
        }
        let Some(lease) = self.acquire_lease(&[AccountRole::Similar], false) else {
            return Vec::new();
        };
        self.similar_done.insert(key, std::time::Instant::now());

        let acc_id = lease.account_id.clone();
        let client = lease.client.clone();
        let (out, ok) = async {
            let resolved = match client.resolve_username(username).await {
                Ok(Some(peer)) => peer,
                Ok(None) => return (Vec::new(), true),
                Err(e) => {
                    self.handle_invocation_error(&acc_id, &e);
                    return (Vec::new(), false);
                }
            };
            let grammers_client::peer::Peer::Channel(chan) = resolved else {
                return (Vec::new(), true);
            };
            let input_channel = tl::enums::InputChannel::Channel(tl::types::InputChannel {
                channel_id: chan.raw.id,
                access_hash: chan.raw.access_hash.unwrap_or(0),
            });
            let req = tl::functions::channels::GetChannelRecommendations {
                channel: Some(input_channel),
            };
            match client.invoke(&req).await {
                Ok(tl::enums::messages::Chats::Chats(chats)) => {
                    (extract_usernames_from_tl_chats(&chats.chats), true)
                }
                Ok(tl::enums::messages::Chats::Slice(slice)) => {
                    (extract_usernames_from_tl_chats(&slice.chats), true)
                }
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
        let Some(lease) = self.acquire_lease(&[AccountRole::Resident], false) else {
            return Ok(None);
        };
        let acc_id = lease.account_id.clone();
        let client = lease.client.clone();
        let invite_link = format!("https://t.me/+{invite_hash}");
        let (out, ok) = match client.accept_invite_link(&invite_link).await {
            Ok(Some(peer)) => {
                let (id, title, ptype) = match &peer {
                    grammers_client::peer::Peer::Channel(c) => {
                        (c.raw.id, c.title().to_string(), "group".to_string())
                    }
                    grammers_client::peer::Peer::Group(g) => (
                        g.id().bare_id().unwrap_or(0),
                        g.title().unwrap_or("Private Group").to_string(),
                        "group".to_string(),
                    ),
                    grammers_client::peer::Peer::User(u) => (
                        u.id().bare_id().unwrap_or(0),
                        u.full_name(),
                        "channel".to_string(),
                    ),
                    other => (
                        other.id().bare_id().unwrap_or(0),
                        other.name().unwrap_or("Community").to_string(),
                        "forum".to_string(),
                    ),
                };
                let tg_peer = TgPeer {
                    id: -id.abs(),
                    username: None,
                    invite_hash: Some(invite_hash.to_string()),
                    peer_type: ptype,
                    title,
                    about: String::new(),
                    member_count: 0,
                    online_count: 0,
                    avg_views: 0.0,
                    active_posters_ratio: 0.0,
                    tgcred_score: 0.15,
                    quality_score: 0.5,
                    impersonation_risk: false,
                    is_nsfw: false,
                    simhash: 0,
                    status: "active".to_string(),
                    tier: "E".to_string(),
                    tier_since: Some(chrono::Utc::now()),
                    resident_account_id: Some(acc_id.clone()),
                    last_crawled_msg_id: 0,
                    last_message_at: Some(Utc::now()),
                    updated_at: Utc::now(),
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
                peer.status = "dead".to_string();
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

fn extract_usernames_from_tl_chats(chats: &[tl::enums::Chat]) -> Vec<String> {
    let mut out = Vec::new();
    for chat in chats {
        if let tl::enums::Chat::Channel(c) = chat {
            if let Some(u) = &c.username {
                out.push(u.to_ascii_lowercase());
            }
        }
    }
    out
}

#[cfg(test)]
mod pool_role_tests {
    use super::*;

    fn account(roles: Vec<&str>) -> CrawlerAccount {
        CrawlerAccount {
            id: "acc".into(),
            phone_masked: "mask".into(),
            session_path: "session".into(),
            proxy_url: None,
            status: "healthy".into(),
            flood_wait_until: None,
            joined_groups_count: 0,
            daily_joins: 0,
            total_crawled: 0,
            health_score: 100.0,
            roles: roles.into_iter().map(str::to_string).collect(),
            cooldown_until: None,
        }
    }

    #[test]
    fn parses_and_normalizes_known_roles() {
        assert_eq!(AccountRole::parse("EXECUTOR_RESERVED"), Some(AccountRole::ExecutorReserved));
        let roles = normalize_account_roles(&[
            "executor_reserved".into(),
            "executor".into(),
            "executor_reserved".into(),
            "gone".into(),
        ]);
        assert_eq!(roles, vec!["executor_reserved", "executor"]);
    }

    #[test]
    fn empty_roles_fall_back_to_legacy_resident_similar() {
        let legacy = account(vec![]);
        assert!(account_has_role(&legacy, AccountRole::Resident));
        assert!(account_has_role(&legacy, AccountRole::Similar));
        assert!(!account_has_role(&legacy, AccountRole::Executor));
        assert!(!account_has_role(&legacy, AccountRole::Listener));
    }

    #[test]
    fn explicit_roles_are_isolated() {
        let reserved = account(vec!["executor_reserved"]);
        assert!(account_has_role(&reserved, AccountRole::ExecutorReserved));
        assert!(!account_has_role(&reserved, AccountRole::Listener));
        assert!(!account_has_role(&reserved, AccountRole::Resident));
    }
}


fn looks_like_listener_keyword(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.len() > 120 || t.starts_with('/') {
        return false;
    }
    if t.starts_with("http://") || t.starts_with("https://") || t.contains("t.me/") {
        return false;
    }
    t.chars().any(|c| c.is_alphanumeric())
}

async fn resolve_listener_sources(
    client: &Client,
    sources: &[CollectionSource],
) -> HashMap<i64, CollectionSource> {
    let mut map = HashMap::new();
    for src in sources {
        if !src.enabled || src.kind != "search_group" {
            continue;
        }
        if !matches!(src.mode.as_str(), "listen" | "listen_active") {
            continue;
        }
        let Some(crate::discovery::SnowballTarget::PublicUsername(uname)) =
            crate::discovery::SnowballTarget::parse_single(&src.target)
        else {
            continue;
        };
        match client.resolve_username(&uname).await {
            Ok(Some(peer)) => {
                if let Some(bare) = peer.id().bare_id() {
                    map.insert(bare, src.clone());
                }
            }
            Ok(None) => {}
            Err(e) => warn!("listener could not resolve search group @{uname}: {e}"),
        }
    }
    map
}

async fn run_listener_stream(
    client: Client,
    updates: mpsc::Receiver<UpdatesLike>,
    storage: Arc<dyn StorageRepository>,
    account_id: String,
    active: Arc<AtomicBool>,
) {
    // grammers requires dialog peers to be cached once so update gaps can be resolved by sequence.
    let mut dialogs = client.iter_dialogs();
    for _ in 0..100 {
        match dialogs.next().await {
            Ok(Some(_)) => {}
            _ => break,
        }
    }
    let mut stream = match client.stream_updates(updates, Default::default()).await {
        Ok(stream) => stream,
        Err(e) => {
            warn!("listener {account_id} could not start update stream: {e}");
            return;
        }
    };
    let mut source_map: HashMap<i64, CollectionSource> = HashMap::new();
    let mut last_refresh: Option<std::time::Instant> = None;
    let mut recent: HashMap<String, std::time::Instant> = HashMap::new();
    loop {
        let update = match stream.next().await {
            Ok(u) => u,
            Err(e) => {
                warn!("listener {account_id} update stream ended: {e}");
                break;
            }
        };
        if !active.load(Ordering::Relaxed) {
            continue;
        }
        let grammers_client::update::Update::NewMessage(msg) = update else {
            continue;
        };
        let text = msg.text().trim().to_string();
        if msg.outgoing() || text.is_empty() || !looks_like_listener_keyword(&text) {
            continue;
        }
        if let Some(grammers_client::peer::Peer::User(user)) = msg.sender() {
            if user.is_bot() {
                continue;
            }
        }
        let Some(peer_bare) = msg.peer_id().bare_id() else {
            continue;
        };
        let now = std::time::Instant::now();
        let stale = last_refresh
            .map(|t| now.duration_since(t) > std::time::Duration::from_secs(30))
            .unwrap_or(true);
        let miss_recent = source_map.get(&peer_bare).is_none()
            && last_refresh
                .map(|t| now.duration_since(t) > std::time::Duration::from_secs(10))
                .unwrap_or(true);
        if stale || miss_recent {
            let sources = storage.list_collection_sources().await.unwrap_or_default();
            source_map = resolve_listener_sources(&client, &sources).await;
            last_refresh = Some(now);
        }
        let Some(source) = source_map.get(&peer_bare) else {
            continue;
        };
        let keyword: String = text.chars().take(100).collect();
        let key = keyword.to_lowercase();
        recent.retain(|_, t| now.duration_since(*t) < std::time::Duration::from_secs(60));
        if recent.contains_key(&key) {
            continue;
        }
        recent.insert(key, now);
        match crate::collection::enqueue_keyword_task_storage(
            storage.as_ref(),
            &keyword,
            Some(source.id),
            "group_listen",
            source.priority.max(10),
        )
        .await
        {
            Ok(task) => info!(
                "listener {account_id} captured keyword from {} -> task #{}",
                source.name, task.id
            ),
            Err(e) => warn!("listener {account_id} could not enqueue keyword: {e}"),
        }
    }
}
