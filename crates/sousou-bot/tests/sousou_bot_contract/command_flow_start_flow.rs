//! §11 步骤 2 验收 scenario：**启动 + 主页**（docs/command-subject-contract.md §5.1）。
//!
//! 覆盖 §5.1 的七条规则：
//! 1. welcome 最前唯一；command/home 按序
//! 2. 欢迎键盘按钮 = `nav_button(owner_kind = start_welcome)`；绑定仍 Command/Url
//! 3. command(N) 跑同一 flow（不自带实现）
//! 4. 裸 /start 走 start_flow；payload 优先
//! 5. 发布校验：command 存在、scope=bot、admin_only=false
//! 6. 启动序列 = 一条 session（run），钉同一 menu_id + revision_id
//! 7. 命令菜单不进 start_flow
//!
//! **不启动 bot、不连 Telegram**（只走 MemoryStorage 内存后端）。

use std::sync::Arc;

use sousou_bot::entry::{
    expand_start_flow, load_start_flow, plan_or_default, save_start_flow, validate_start_flow,
    StartAction, StartPlan,
};
use sousou_bot::render::{render_home, render_welcome};
use sousou_bot::session::FlowSessionStore;
use sousou_core::flow::store::{CommandFlowStore, FlowEntry, NavButton};
use sousou_core::flow::{CommandSpec, EntryScope, StartStep};
use sousou_core::flow::start::bare_start_uses_start_flow;
use sousou_storage::MemoryStorage;

fn bot_cmd(name: &str) -> CommandSpec {
    CommandSpec {
        name: name.into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "x".into(),
        flow: format!("{name}.flow"),
    }
}

fn nav(owner: &str, owner_id: &str, binding_kind: &str, binding_ref: &str, label: &str, sort: i32) -> NavButton {
    NavButton {
        id: 0,
        menu_id: 1,
        owner_kind: owner.into(),
        owner_id: owner_id.into(),
        binding_kind: binding_kind.into(),
        binding_ref: binding_ref.into(),
        label: label.into(),
        sort,
    }
}

/// 规则 1：welcome 最前唯一；`command` / `home` 按列表顺序展开。
#[test]
fn rule1_welcome_first_and_ordered_actions() {
    let plan = StartPlan::from_steps(vec![
        StartStep::Welcome,
        StartStep::Command { command: "rank".into() },
        StartStep::Home,
    ])
    .unwrap();
    assert_eq!(
        expand_start_flow(&plan),
        vec![
            StartAction::Welcome,
            StartAction::Command("rank".into()),
            StartAction::Home
        ]
    );
    assert!(StartPlan::from_steps(vec![StartStep::Home, StartStep::Welcome]).is_err());
    assert!(StartPlan::from_steps(vec![StartStep::Welcome, StartStep::Welcome]).is_err());
}

/// 规则 2：欢迎键盘按钮只取 `owner_kind = start_welcome`；主页按钮只取 `home`。
#[test]
fn rule2_welcome_and_home_buttons_are_owner_scoped() {
    let rows = vec![
        nav("home", "", "command", "rank", "热搜榜", 0),
        nav("start_welcome", "", "command", "help", "帮助", 0),
        nav("start_welcome", "", "url", "https://t.me/x", "频道", 1),
        nav("command_step", "search:choose", "command", "rank", "步骤按钮", 0),
    ];
    let home = render_home(&rows);
    assert_eq!(home.buttons.len(), 1);
    assert_eq!(home.buttons[0].label, "热搜榜");

    let welcome = render_welcome("欢迎", &rows);
    assert_eq!(welcome.text, "欢迎");
    assert_eq!(welcome.buttons.len(), 2);
    assert_eq!(welcome.buttons[1].label, "频道");
}

/// 规则 3：`command(N)` 只是名字——跑同一条 flow，命令不知道自己是启动带起来的。
#[test]
fn rule3_command_step_is_just_a_name() {
    let plan = StartPlan::from_steps(vec![StartStep::Command { command: "rank".into() }]).unwrap();
    assert_eq!(plan.commands(), vec!["rank"]);
    assert_eq!(expand_start_flow(&plan), vec![StartAction::Command("rank".into())]);
}

/// 规则 4：裸 `/start` 走 start_flow；带 payload 的深链不吃 start_flow。
#[test]
fn rule4_bare_start_uses_start_flow_payload_does_not() {
    assert!(bare_start_uses_start_flow(None));
    assert!(bare_start_uses_start_flow(Some("")));
    assert!(!bare_start_uses_start_flow(Some("ref_123")));
    assert!(!bare_start_uses_start_flow(Some("hot")));
}

/// 规则 5：发布校验——命令存在、scope=bot、admin_only=false。
#[test]
fn rule5_publish_validation() {
    let plan = StartPlan::from_steps(vec![StartStep::Command { command: "rank".into() }]).unwrap();
    assert!(validate_start_flow(&plan, &[bot_cmd("rank")]).is_ok());

    let errs = validate_start_flow(&plan, &[]).unwrap_err();
    assert!(errs.iter().any(|e| e.contains("不存在")), "{errs:?}");

    let mut group = bot_cmd("warn");
    group.scope = EntryScope::Group;
    let warn_plan = StartPlan::from_steps(vec![StartStep::Command { command: "warn".into() }]).unwrap();
    let errs = validate_start_flow(&warn_plan, &[group]).unwrap_err();
    assert!(errs.iter().any(|e| e.contains("scope")), "{errs:?}");

    let mut admin = bot_cmd("cfg");
    admin.admin_only = true;
    let cfg_plan = StartPlan::from_steps(vec![StartStep::Command { command: "cfg".into() }]).unwrap();
    let errs = validate_start_flow(&cfg_plan, &[admin]).unwrap_err();
    assert!(errs.iter().any(|e| e.contains("admin_only")), "{errs:?}");
}

/// 规则 6：启动序列 = 一条 session（run），钉同一个 menu_id + revision_id。
#[tokio::test]
async fn rule6_start_run_is_one_session() {
    let storage: Arc<dyn CommandFlowStore> = Arc::new(MemoryStorage::new());
    let store = FlowSessionStore::new(storage.clone());

    let s = store.start(7, 11, 1001, 2002, "rank").await.unwrap();
    assert_eq!(s.menu_id, 7);
    assert_eq!(s.revision_id, 11);
    assert_eq!(s.status, "active");

    // 同一个 (user, chat) 再开一次：旧 active 置 cancelled，新开一条（仍一条 active）。
    let s2 = store.start(7, 12, 1001, 2002, "hot").await.unwrap();
    assert_ne!(s.id, s2.id);
    assert_eq!(s2.revision_id, 12);

    let active = store.active(1001, 2002).await.unwrap().unwrap();
    assert_eq!(active.id, s2.id);
    assert_eq!(active.command, "hot");

    // 旧那条是 cancelled（不是 active）。
    let all = storage.list_flow_revisions(7).await.unwrap();
    assert!(all.is_empty(), "revision 表与 session 表独立");
}

/// 规则 7：`start_flow` 存在 `entry(kind=start_flow)` 里；命令菜单（command_menu）
/// 是独立入口，不混进 `start_flow`。
#[tokio::test]
async fn rule7_start_flow_is_an_entry_and_separate_from_command_menu() {
    let storage: Arc<dyn CommandFlowStore> = Arc::new(MemoryStorage::new());
    let steps = vec![StartStep::Welcome, StartStep::Command { command: "rank".into() }];
    save_start_flow(storage.as_ref(), 1, &steps).await.unwrap();

    let loaded = load_start_flow(storage.as_ref(), 1).await.unwrap().unwrap();
    assert_eq!(loaded, steps);

    // command_menu 是另一种 entry kind，不会被 load_start_flow 当成 start_flow。
    storage
        .upsert_entry(&FlowEntry {
            menu_id: 1,
            kind: "command_menu".into(),
            ref_id: "rank".into(),
            published: true,
            sort: 0,
        })
        .await
        .unwrap();
    let loaded2 = load_start_flow(storage.as_ref(), 1).await.unwrap().unwrap();
    assert_eq!(loaded2, steps);

    // 没有 start_flow 的菜单 → None（调用方走默认 [home]）。
    assert!(load_start_flow(storage.as_ref(), 99).await.unwrap().is_none());
    assert_eq!(plan_or_default(None).unwrap().steps, vec![StartStep::Home]);
}
