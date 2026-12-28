//! 子 Bot 监管：定时同步实例、资料巡检、托管 BOT 更新与克隆成功回执。
//! 启动器 `launch_bot_runtime` 在 `bot_launch.rs`（主 Bot / 子 Bot 同一套运行时）。
//! 从 handlers.rs 按编排用例纵切。

use super::bot_launch::{launch_bot_runtime, BotLaunchSpec};
use super::*;

/// 子 Bot 同步周期：定时从 `bot_instances` 读取启用实例，动态拉起/停止 polling。
const SUB_BOT_SYNC_INTERVAL: Duration = Duration::from_secs(20);
/// 子 Bot 资料巡检周期：发现用户经 BotFather 改掉名称/简介/描述后暂停收益并通知。
const SUB_BOT_PROFILE_SWEEP_INTERVAL: Duration = Duration::from_secs(600);

#[derive(Clone)]
pub(crate) struct SubBotHandle {
    pub(super) stop: watch::Sender<bool>,
    /// token_cipher 指纹：Token 被替换时重启该实例。
    pub(super) fingerprint: String,
}

/// `run_sub_bot_supervisor` 的启动参数（§5.3 T4：10 个位置参数收 struct）。
pub(super) struct SubBotSupervisorArgs {
    pub handles: Arc<dashmap::DashMap<String, SubBotHandle>>,
    pub engine: Arc<SearchEngine>,
    pub payment: Option<Arc<sousou_payments::PaymentService>>,
    pub group_prefixes: Vec<String>,
    pub public_base_url: Option<String>,
    pub withdraw_min_cents: i64,
    pub env_usernames: Vec<String>,
    pub enable_ingress: bool,
    pub enable_jobs: bool,
    pub shutdown: watch::Receiver<bool>,
}

/// 子 Bot 监管循环：每 20s 同步 `bot_instances`（拉起/停止），每 10min 巡检资料漂移。
///
/// 启动参数收进 [`SubBotSupervisorArgs`]（§5.3 T4：10 个位置参数收 struct）。
pub(super) async fn run_sub_bot_supervisor(args: SubBotSupervisorArgs) {
    let SubBotSupervisorArgs {
        handles,
        engine,
        payment,
        group_prefixes,
        public_base_url,
        withdraw_min_cents,
        env_usernames,
        enable_ingress,
        enable_jobs,
        mut shutdown,
    } = args;
    let mut sync_ticker = tokio::time::interval(SUB_BOT_SYNC_INTERVAL);
    sync_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let sweep_start = tokio::time::Instant::now() + SUB_BOT_PROFILE_SWEEP_INTERVAL;
    let mut sweep_ticker = tokio::time::interval_at(sweep_start, SUB_BOT_PROFILE_SWEEP_INTERVAL);
    sweep_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = sync_ticker.tick() => {
                sync_sub_bot_instances(&SubBotSyncContext {
                    handles: &handles,
                    engine: &engine,
                    payment: &payment,
                    group_prefixes: &group_prefixes,
                    public_base_url: &public_base_url,
                    withdraw_min_cents,
                    env_usernames: &env_usernames,
                    enable_ingress,
                    enable_jobs,
                })
                .await;
            }
            _ = sweep_ticker.tick() => {
                if enable_ingress {
                    sweep_sub_bot_profiles(&handles, &engine).await;
                }
            }
        }
    }
    for entry in handles.iter() {
        let _ = entry.value().stop.send(true);
    }
}

/// `sync_sub_bot_instances` 的一次同步上下文（§5.3 T4：9 参收成 1 个 request）。
struct SubBotSyncContext<'a> {
    handles: &'a Arc<dashmap::DashMap<String, SubBotHandle>>,
    engine: &'a Arc<SearchEngine>,
    payment: &'a Option<Arc<sousou_payments::PaymentService>>,
    group_prefixes: &'a [String],
    public_base_url: &'a Option<String>,
    withdraw_min_cents: i64,
    env_usernames: &'a [String],
    enable_ingress: bool,
    enable_jobs: bool,
}

async fn sync_sub_bot_instances(ctx: &SubBotSyncContext<'_>) {
    let &SubBotSyncContext {
        handles,
        engine,
        payment,
        group_prefixes,
        public_base_url,
        withdraw_min_cents,
        env_usernames,
        enable_ingress,
        enable_jobs,
    } = ctx;
    let instances = match engine.storage.list_bot_instances().await {
        Ok(rows) => rows,
        Err(e) => {
            warn!("sub-bot supervisor: list_bot_instances failed: {e}");
            return;
        }
    };
    let active: std::collections::HashMap<String, BotInstance> = instances
        .into_iter()
        .filter(|i| i.is_active)
        .map(|i| (i.bot_username.clone(), i))
        .collect();

    // 1) 停掉已禁用 / 被删除 / Token 已更换的实例。
    let running: Vec<String> = handles.iter().map(|e| e.key().clone()).collect();
    for key in running {
        let stop = match active.get(&key) {
            None => true,
            Some(inst) => handles
                .get(&key)
                .map(|h| h.fingerprint != inst.token_cipher)
                .unwrap_or(false),
        };
        if stop {
            if let Some((_, handle)) = handles.remove(&key) {
                let _ = handle.stop.send(true);
                info!("Stopped sub-bot @{key}");
            }
        }
    }

    if active.is_empty() {
        return;
    }
    // 2) 拉起新增 / 重启后的实例；与主 Bot 共用同一套 launch_bot_runtime。
    // 品牌按 BOT 逐个解析（BOT → 绑定 → 菜单 → 品牌），克隆 BOT 继承父系统 BOT 的菜单。
    for (key, inst) in active {
        if handles.contains_key(&key) {
            continue;
        }
        let brand = sousou_core::brand::brand_for_bot(engine.storage.as_ref(), &inst.bot_username).await;
        // 资料模板是全局的（`_brand` 未参与渲染），按需取一次即可。
        let global_profile = crate::profile::load(engine, &brand).await;
        let token = match crate::token_crypto::decrypt_token(&inst.token_cipher) {
            Ok(token) => token,
            Err(e) => {
                warn!("sub-bot @{key}: token decrypt failed: {e}");
                continue;
            }
        };
        let (stop_tx, stop_rx) = watch::channel(false);
        handles.insert(
            key.clone(),
            SubBotHandle {
                stop: stop_tx,
                fingerprint: inst.token_cipher.clone(),
            },
        );
        let expected = crate::profile::named_profile(&global_profile, &brand, &inst.bot_name);
        let bot = crate::profile::bot_for_token(&token).throttle(Limits::default());
        let endpoint = BotEndpointConfig {
            token,
            username: inst.bot_username.clone(),
            profile_mode: inst.profile_mode,
            companion_bot_username: inst.companion_bot_username.clone(),
        };
        tokio::spawn(launch_bot_runtime(BotLaunchSpec {
            bot,
            endpoint,
            bot_id: inst.bot_id.unwrap_or(0),
            brand: brand.clone(),
            bot_profile: expected,
            engine: engine.clone(),
            group_prefixes: group_prefixes.to_vec(),
            public_base_url: public_base_url.clone(),
            withdraw_min_cents,
            payment: payment.clone(),
            shutdown: stop_rx,
            bind_webapp_menu: false,
            owner_tg_uid: inst.owner_tg_uid,
            env_bot_usernames: env_usernames.to_vec(),
            enable_ingress,
            enable_jobs,
        }));
        info!("Started sub-bot @{key} (owner={:?})", inst.owner_tg_uid);
    }
}

/// 资料巡检：只对当前 active 实例读取 Telegram 实际资料并与平台期望比对。
/// 网络失败不误判为漂移；发现漂移则置 `profile_aligned=false`、`revenue_enabled=false`，
/// 并仅在同一次“对齐 -> 漂移”转换时通知绑定人；恢复一致后自动重新启用。
async fn sweep_sub_bot_profiles(handles: &Arc<dashmap::DashMap<String, SubBotHandle>>, engine: &Arc<SearchEngine>) {
    let instances = match engine.storage.list_bot_instances().await {
        Ok(rows) => rows,
        Err(e) => {
            warn!("sub-bot profile sweep: list failed: {e}");
            return;
        }
    };
    if instances.is_empty() {
        return;
    }
    // 每个实例按自己的菜单解析品牌（BOT → 绑定 → 菜单 → 品牌）。
    let global_profile = crate::profile::load(engine, &sousou_core::brand::Brand::default()).await;

    for inst in instances.into_iter().filter(|i| i.is_active) {
        if !handles.contains_key(&inst.bot_username) {
            continue;
        }
        let brand = sousou_core::brand::brand_for_bot(engine.storage.as_ref(), &inst.bot_username).await;
        let token = match crate::token_crypto::decrypt_token(&inst.token_cipher) {
            Ok(token) => token,
            Err(_) => continue,
        };
        // 名字必须含品牌关键词这条只约束用户克隆 BOT（§5 资料守卫；guard_user_bot_profile
        // 对 owner=None 的系统级 BOT 直接放行）。系统 BOT 的名字由后台设定（可含旧品牌拉丁名），
        // 巡检若套同一规则会把正常系统 BOT 误判成 name 漂移（2026-12-28：aiosoubot 名 SouSou、
        // 品牌「搜搜」→ 被误钉成 profile_aligned=false / revenue_enabled=false）。
        let name_valid = sweep_bot_name_valid(&inst, &brand);
        let expected = crate::profile::named_profile(
            &global_profile,
            &brand,
            name_valid.as_deref().unwrap_or(&inst.bot_name),
        );
        let actual = match crate::profile::fetch_profile(&token).await {
            Ok(actual) => actual,
            Err(e) => {
                warn!("sub-bot @{} profile fetch failed: {e}", inst.bot_username);
                continue;
            }
        };
        let mut drift: Vec<String> = Vec::new();
        if name_valid.is_err() {
            drift.push("name".to_string());
        }
        for field in expected.diff(&actual) {
            if !drift.iter().any(|f| f == field) {
                drift.push(field.to_string());
            }
        }
        let aligned = drift.is_empty();
        let revenue_enabled = aligned;
        if aligned == inst.profile_aligned && revenue_enabled == inst.revenue_enabled {
            continue;
        }
        let _ = engine
            .storage
            .set_bot_instance_profile_state(
                &inst.bot_username,
                aligned,
                &drift,
                revenue_enabled,
            )
            .await;
        if aligned {
            info!("sub-bot @{} profile realigned; revenue restored", inst.bot_username);
        } else {
            warn!(
                "sub-bot @{} profile drift detected: {}",
                inst.bot_username,
                drift.join(",")
            );
            if inst.profile_aligned {
                notify_sub_bot_drift(engine, &inst, &brand, &drift).await;
            }
        }
    }
}

/// 资料漂移通知绑定人：统一走通知层（事件身份幂等；瞬时失败重试）。
async fn notify_sub_bot_drift(
    engine: &Arc<SearchEngine>,
    inst: &BotInstance,
    brand: &crate::brand::Brand,
    drift: &[String],
) {
    if let Some(owner) = inst.owner_tg_uid.filter(|uid| *uid > 0) {
        let fields = drift.join(" / ");
        crate::jobs::enqueue_notify(
            engine.storage.as_ref(),
            &brand.name,
            owner,
            "sub_bot_drift",
            serde_json::json!({
                "机器人用户名": inst.bot_username,
                "字段": fields,
            }),
            &format!("sub_bot_drift:{}:{owner}", inst.bot_username),
            None,
        )
        .await;
    }
}

/// 巡检时判断一个实例的 `bot_name` 是否有效（名字必须含品牌关键词这条只约束用户克隆 BOT）。
///
/// 依据 `docs/sub-bot-contract.md` §5：`guard_user_bot_profile` 只对 `owner_tg_uid.is_some()`
/// 的克隆 BOT 生效，系统级 BOT 直接放行；巡检用同一口径，否则系统 BOT 的合法名字
/// （可含旧品牌拉丁名，如 `SouSou`）在品牌改成中文名后会被误判成 `name` 漂移。
fn sweep_bot_name_valid(
    inst: &BotInstance,
    brand: &sousou_core::brand::Brand,
) -> std::result::Result<String, String> {
    if inst.owner_tg_uid.is_some() {
        crate::profile::validate_sub_bot_name(&inst.bot_name, brand)
    } else {
        Ok(inst.bot_name.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(owner: Option<i64>, name: &str) -> BotInstance {
        let now = chrono::Utc::now();
        BotInstance {
            bot_username: "aiosoubot".into(),
            bot_id: None,
            owner_tg_uid: owner,
            bot_name: name.into(),
            token_cipher: String::new(),
            token_masked: String::new(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
            parent_bot_username: None,
            is_active: true,
            profile_aligned: true,
            profile_drift: Vec::new(),
            revenue_enabled: true,
            last_profile_check_at: None,
            last_seen_at: None,
            total_queries: 0,
            created_at: now,
            updated_at: now,
        }
    }

    /// 系统级 BOT（owner=None）的合法名字（旧品牌拉丁名）不应被巡检判成 name 漂移。
    #[test]
    fn system_bot_name_is_not_keyword_validated() {
        let brand = sousou_core::brand::Brand::default();
        assert!(sweep_bot_name_valid(&inst(None, "SouSou"), &brand).is_ok());
    }

    /// 用户克隆 BOT 仍必须含品牌关键词（与 guard_user_bot_profile 同口径）。
    #[test]
    fn clone_bot_name_still_requires_brand_keyword() {
        let brand = sousou_core::brand::Brand::default();
        assert!(sweep_bot_name_valid(&inst(Some(42), "SouSou"), &brand).is_err());
        assert!(sweep_bot_name_valid(&inst(Some(42), "搜搜助手"), &brand).is_ok());
    }
}
