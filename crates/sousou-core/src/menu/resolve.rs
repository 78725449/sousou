//! 「菜单 = 品牌」的唯一解析链（`docs/menu-brand-contract.md` §1 / §4 / §9.3）：
//! **BOT → 绑定 → 菜单 → 品牌**。
//!
//! - 系统 BOT：自己的 `bot_menu_bindings` 绑定 → 该菜单；
//! - 克隆 BOT：父系统 BOT 的绑定（继承父菜单）；父无效 → 主 BOT；
//! - 未绑定：最早创建的菜单（主菜单）；一条菜单都没有 → `None`；
//! - 预览/模拟：`pinned_menu_id` 固定某个菜单（忽略绑定）。
//!
//! 运行时（`sousou-bot`）、`brand::brand_for_bot`、后台 BOT 列表的「菜单（品牌）」列
//! 全部走这里，**禁止各自再写一份解析链**。本模块也是 `menu/*` 唯一的 storage 读取点。
//!
//! 菜单行只保留品牌配置（`brand_name` / `official_channel` / `menu_button`）；
//! 旧的 `MenuDoc` 页面树已按 §11 步骤 6 删除，屏幕由命令 flow 现场生成。

use std::collections::{BTreeSet, HashMap};

use crate::brand::Brand;
use crate::menu::store::Menu;
use crate::models::BotInstance;
use crate::peer_identity::normalize_public_username;
use crate::traits::StorageRepository;

/// 一个 BOT 的菜单归属解析结果。
#[derive(Debug, Clone)]
pub struct BotMenuResolution {
    /// 菜单归属的系统 BOT：系统 BOT 是自己；克隆 BOT 是父系统 BOT（无效 → 主 BOT）。
    pub owner_system_bot: String,
    /// 是否命中 `owner_system_bot` 的直接绑定；`false` = 回退第一条菜单（主菜单）。
    pub bound: bool,
    /// 非自有绑定时的继承来源：克隆 BOT = 归属的系统 BOT；未绑定的系统 BOT = 主 BOT（自己是主 BOT 则 `None`）。
    pub inherited_from: Option<String>,
    pub menu: Option<Menu>,
}

/// 纯规则：BOT 的菜单归属系统 BOT。
///
/// - 系统 BOT（`is_clone == false`）→ 自己；
/// - 克隆 BOT → 父 BOT 用户名（仅当它是系统 BOT）；否则主 BOT。
pub fn bot_menu_owner(
    key: &str,
    is_clone: bool,
    parent: Option<&str>,
    parent_is_system_bot: bool,
    main_bot: &str,
) -> String {
    if !is_clone {
        return key.to_string();
    }
    match parent {
        Some(p) if parent_is_system_bot && !p.is_empty() => p.to_string(),
        _ => main_bot.to_string(),
    }
}

/// 继承来源（`menu_inherited_from`）：克隆 BOT = 归属系统 BOT；未绑定的系统 BOT = 主 BOT（自己是主 BOT 则 `None`）。
fn inherited_from(key: &str, is_clone: bool, owner: &str, bound: bool, main_bot: &str) -> Option<String> {
    if is_clone {
        return (!owner.is_empty()).then(|| owner.to_string());
    }
    if bound || main_bot.is_empty() || main_bot == key {
        return None;
    }
    Some(main_bot.to_string())
}

/// 解析 BOT 的菜单归属（唯一实现；运行时 / `brand_for_bot` 走这条）。
///
/// `instance` = 该 BOT 的 DB 实例行；环境变量 BOT 可能没有实例行，传 `None`。
pub async fn resolve_bot_menu(
    storage: &dyn StorageRepository,
    bot_username: &str,
    instance: Option<&BotInstance>,
    env_bot_usernames: &[String],
) -> BotMenuResolution {
    let key = normalize_public_username(bot_username);
    let main = main_system_bot(storage, env_bot_usernames, &key).await;
    let is_clone = instance.is_some_and(|i| i.owner_tg_uid.is_some());
    let parent = instance
        .and_then(|i| i.parent_bot_username.as_deref())
        .map(normalize_public_username);
    let parent_is_system = match parent.as_deref() {
        Some(p) => is_system_bot(storage, env_bot_usernames, p).await,
        None => false,
    };
    let owner = bot_menu_owner(&key, is_clone, parent.as_deref(), parent_is_system, &main);
    let (bound, menu) = match bound_menu(storage, &owner).await {
        Some(menu) => (true, Some(menu)),
        None => (false, first_menu(storage).await),
    };
    BotMenuResolution {
        inherited_from: inherited_from(&key, is_clone, &owner, bound, &main),
        owner_system_bot: owner,
        bound,
        menu,
    }
}

/// 没有 ctx 的调用方（`brand_for_bot` 等）：自行查实例行再走 [`resolve_bot_menu`]。
pub async fn resolve_bot_menu_by_storage(
    storage: &dyn StorageRepository,
    bot_username: &str,
    env_bot_usernames: &[String],
) -> BotMenuResolution {
    let key = normalize_public_username(bot_username);
    let instance = storage.get_bot_instance(&key).await.ok().flatten();
    resolve_bot_menu(storage, &key, instance.as_ref(), env_bot_usernames).await
}

/// 本 BOT 当前生效品牌（只跟绑定链走的候选菜单，与发布状态无关）。
pub async fn resolve_brand(
    storage: &dyn StorageRepository,
    bot_username: &str,
    owner_tg_uid: Option<i64>,
    env_bot_usernames: &[String],
    pinned_menu_id: Option<i64>,
) -> Brand {
    let candidate = if let Some(menu_id) = pinned_menu_id {
        storage.get_menu(menu_id).await.ok().flatten()
    } else {
        let instance = if owner_tg_uid.is_some() {
            storage
                .get_bot_instance(&normalize_public_username(bot_username))
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        resolve_bot_menu(storage, bot_username, instance.as_ref(), env_bot_usernames)
            .await
            .menu
    };
    candidate.map(|m| m.brand()).unwrap_or_default()
}

/// 批量解析快照（后台 BOT 列表每行共用：一次加载，纯内存解析，避免逐行查库）。
pub struct BotMenuDirectory {
    /// 全部菜单，id ASC（第一条 = 主菜单）。
    menus: Vec<Menu>,
    /// `bot_username → menu_id`。
    bindings: HashMap<String, i64>,
    /// 系统 BOT 用户名集合（env + DB `owner_tg_uid.is_none()`）。
    systems: BTreeSet<String>,
    /// `bot_username → 是否克隆 BOT`。
    clones: HashMap<String, bool>,
    /// `bot_username → parent_bot_username`（归一化后）。
    parents: HashMap<String, String>,
    main_bot: String,
}

impl BotMenuDirectory {
    /// 由已加载的列表构造（`bindings` 为 `list_bot_menu_bindings()` 的结果）。
    pub fn new(
        menus: Vec<Menu>,
        bindings: &[(String, i64)],
        instances: &[BotInstance],
        env_bot_usernames: &[String],
    ) -> Self {
        let systems: BTreeSet<String> = env_bot_usernames
            .iter()
            .map(|u| normalize_public_username(u))
            .filter(|u| !u.is_empty())
            .chain(
                instances
                    .iter()
                    .filter(|i| i.owner_tg_uid.is_none())
                    .map(|i| normalize_public_username(&i.bot_username)),
            )
            .collect();
        let clones = instances
            .iter()
            .map(|i| (normalize_public_username(&i.bot_username), i.owner_tg_uid.is_some()))
            .collect();
        let parents = instances
            .iter()
            .filter_map(|i| {
                let parent = i.parent_bot_username.as_deref().map(normalize_public_username)?;
                (!parent.is_empty()).then(|| (normalize_public_username(&i.bot_username), parent))
            })
            .collect();
        let main_bot = env_bot_usernames
            .iter()
            .map(|u| normalize_public_username(u))
            .find(|u| !u.is_empty())
            .or_else(|| systems.iter().next().cloned())
            .unwrap_or_default();
        let bindings = bindings
            .iter()
            .map(|(bot, id)| (normalize_public_username(bot), *id))
            .collect();
        let mut menus = menus;
        menus.sort_by_key(|m| m.id);
        Self { menus, bindings, systems, clones, parents, main_bot }
    }

    pub fn main_bot(&self) -> &str {
        &self.main_bot
    }

    /// 系统 BOT 用户名集合（env + DB `owner_tg_uid.is_none()`）。
    pub fn system_bots(&self) -> &BTreeSet<String> {
        &self.systems
    }

    /// 解析一个 BOT 的菜单归属（与运行时 [`resolve_bot_menu`] 同一规则）。
    pub fn resolve(&self, bot_username: &str) -> BotMenuResolution {
        let key = normalize_public_username(bot_username);
        let is_clone = self.clones.get(&key).copied().unwrap_or(false);
        let parent = self.parents.get(&key).map(String::as_str);
        let parent_is_system = parent.is_some_and(|p| self.systems.contains(p));
        let owner = bot_menu_owner(&key, is_clone, parent, parent_is_system, &self.main_bot);
        let bound_menu = self
            .bindings
            .get(&owner)
            .and_then(|id| self.menus.iter().find(|m| m.id == *id));
        let (bound, menu) = match bound_menu {
            Some(menu) => (true, Some(menu.clone())),
            None => (false, self.menus.first().cloned()),
        };
        BotMenuResolution {
            inherited_from: inherited_from(&key, is_clone, &owner, bound, &self.main_bot),
            owner_system_bot: owner,
            bound,
            menu,
        }
    }

    /// 该 BOT 的品牌（= 候选菜单品牌；没有菜单 → `Brand::default()`）。
    pub fn brand(&self, bot_username: &str) -> Brand {
        self.resolve(bot_username).menu.map(|m| m.brand()).unwrap_or_default()
    }
}

/// 主 BOT：`env_bot_usernames` 第一个非空 → DB 第一个系统 BOT → `fallback`（自身用户名）。
async fn main_system_bot(storage: &dyn StorageRepository, env_bot_usernames: &[String], fallback: &str) -> String {
    if let Some(first) = env_bot_usernames
        .iter()
        .map(|u| normalize_public_username(u))
        .find(|u| !u.is_empty())
    {
        return first;
    }
    if let Ok(system_bots) = storage.list_system_bots().await
        && let Some(first) = system_bots.first()
    {
        return normalize_public_username(&first.bot_username);
    }
    fallback.to_string()
}

async fn is_system_bot(storage: &dyn StorageRepository, env_bot_usernames: &[String], username: &str) -> bool {
    let key = normalize_public_username(username);
    if key.is_empty() {
        return false;
    }
    if env_bot_usernames.iter().any(|u| normalize_public_username(u) == key) {
        return true;
    }
    matches!(storage.get_bot_instance(&key).await, Ok(Some(inst)) if inst.owner_tg_uid.is_none())
}

/// owner 的绑定菜单；未绑定或指向不存在的菜单 → `None`。
async fn bound_menu(storage: &dyn StorageRepository, owner: &str) -> Option<Menu> {
    let menu_id = storage.get_bot_menu_binding(owner).await.ok().flatten()?;
    storage.get_menu(menu_id).await.ok().flatten()
}

/// 第一条菜单（最早创建的菜单 = 主菜单）；没有任何菜单时 `None`。
async fn first_menu(storage: &dyn StorageRepository) -> Option<Menu> {
    storage.list_menus().await.ok().and_then(|menus| menus.into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_menu_owner_follows_contract_rules() {
        // 系统 BOT → 自己。
        assert_eq!(bot_menu_owner("sys_bot", false, None, false, "main_bot"), "sys_bot");
        // 克隆 BOT → 父系统 BOT。
        assert_eq!(bot_menu_owner("clone_bot", true, Some("sys_bot"), true, "main_bot"), "sys_bot");
        // 克隆 BOT 的父不是系统 BOT（或没父）→ 主 BOT。
        assert_eq!(bot_menu_owner("clone_bot", true, Some("other"), false, "main_bot"), "main_bot");
        assert_eq!(bot_menu_owner("clone_bot", true, None, false, "main_bot"), "main_bot");
    }

    #[test]
    fn inherited_from_matches_bot_list_columns() {
        // 有绑定的系统 BOT：不继承。
        assert_eq!(inherited_from("sys_bot", false, "sys_bot", true, "main_bot"), None);
        // 未绑定的系统 BOT（不是主 BOT）：继承主 BOT。
        assert_eq!(
            inherited_from("sys_bot", false, "sys_bot", false, "main_bot").as_deref(),
            Some("main_bot")
        );
        // 主 BOT 自己未绑定：不继承。
        assert_eq!(inherited_from("main_bot", false, "main_bot", false, "main_bot"), None);
        // 克隆 BOT：继承归属系统 BOT。
        assert_eq!(inherited_from("clone_bot", true, "sys_bot", true, "main_bot").as_deref(), Some("sys_bot"));
    }

    fn menu(id: i64, brand_name: &str) -> Menu {
        let now = chrono::Utc::now();
        Menu {
            id,
            brand_name: brand_name.into(),
            official_channel: format!("@{brand_name}"),
            menu_button: "{品牌}发现".into(),
            draft_doc: serde_json::Value::Null,
            published_revision_id: None,
            published_revision_no: None,
            published_doc: None,
            created_at: now,
            updated_by: None,
            updated_at: now,
        }
    }

    #[test]
    fn directory_resolves_bound_clone_and_unbound_from_one_snapshot() {
        let menus = vec![menu(1, "主牌"), menu(2, "副牌")];
        let bindings = vec![("sys_bot".to_string(), 2)];
        let now = chrono::Utc::now();
        let clone = BotInstance {
            bot_username: "clone_bot".into(),
            bot_id: None,
            owner_tg_uid: Some(42),
            bot_name: "克隆".into(),
            token_cipher: String::new(),
            token_masked: String::new(),
            profile_mode: Default::default(),
            companion_bot_username: None,
            parent_bot_username: Some("sys_bot".into()),
            is_active: true,
            profile_aligned: true,
            profile_drift: Vec::new(),
            revenue_enabled: true,
            last_profile_check_at: None,
            last_seen_at: None,
            total_queries: 0,
            created_at: now,
            updated_at: now,
        };
        // 系统 BOT 实例（owner_tg_uid None）登记进 `systems`，父 BOT 才被认作系统 BOT。
        let mut system_bot = clone.clone();
        system_bot.bot_username = "sys_bot".into();
        system_bot.owner_tg_uid = None;
        system_bot.parent_bot_username = None;
        let dir = BotMenuDirectory::new(menus, &bindings, &[system_bot, clone], &["main_bot".to_string()]);
        // 绑定生效。
        let sys = dir.resolve("sys_bot");
        assert!(sys.bound);
        assert_eq!(sys.menu.as_ref().map(|m| m.id), Some(2));
        assert_eq!(dir.brand("sys_bot").name, "副牌");
        // 克隆继承父绑定。
        let clone_res = dir.resolve("clone_bot");
        assert_eq!(clone_res.owner_system_bot, "sys_bot");
        assert_eq!(clone_res.inherited_from.as_deref(), Some("sys_bot"));
        assert_eq!(clone_res.menu.as_ref().map(|m| m.id), Some(2));
        // 未绑定系统 BOT → 第一条菜单 + 继承主 BOT。
        let other = dir.resolve("other_bot");
        assert!(!other.bound);
        assert_eq!(other.menu.as_ref().map(|m| m.id), Some(1));
        assert_eq!(other.inherited_from.as_deref(), Some("main_bot"));
        assert_eq!(dir.main_bot(), "main_bot");
    }
}
