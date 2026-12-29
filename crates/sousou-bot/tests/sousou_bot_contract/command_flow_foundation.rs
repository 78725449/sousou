//! 地基 scenario（docs/command-subject-contract.md §11 步骤 1–2 验收）：
//! 空库启动、空注册表可构建、`[welcome]` 能跑、`start_flow` 结构可跑。
//!
//! 事件序列 → 断言效果序列；**不启动 bot、不连 Telegram、不连 DB**。

use std::collections::BTreeMap;
use std::sync::Arc;

use sousou_bot::entry::StartPlan;
use sousou_bot::flows::engine::FlowEngine;
use sousou_bot::flows::FlowOutcome;
use sousou_bot::render::{home_screen, welcome_screen};
use sousou_bot::session::{FlowSessionStore, FLOW_SESSION_TTL_SECS};
use sousou_core::flow::store::CommandFlowStore;
use sousou_core::flow::{FlowDef, EntryScope, FlowStep, StartStep};
use sousou_storage::MemoryStorage;

/// 空库启动：内存存储（空库）能当 `CommandFlowStore` 用（地基阶段的最小验证）。
#[tokio::test]
async fn empty_store_starts_and_has_no_sessions() {
    let storage: Arc<dyn CommandFlowStore> = Arc::new(MemoryStorage::new());
    let sessions = FlowSessionStore::new(storage);
    assert!(sessions.active(42, 42).await.unwrap().is_none());
    assert_eq!(FLOW_SESSION_TTL_SECS, 600);
}

/// 空注册表能构建引擎，且 `first_outcome` 返回 `None`（没有命令也能启动）。
#[test]
fn empty_registry_builds() {
    let engine = FlowEngine::new(vec![], vec![], BTreeMap::new()).expect("空注册表可构建");
    assert_eq!(engine.first_outcome("anything"), None);
    assert_eq!(engine.commands().count(), 0);
}

/// `[welcome]` 能跑：启动编排只有一个 welcome 步 → 有欢迎、无命令。
#[test]
fn start_flow_with_only_welcome() {
    let plan = StartPlan::from_steps(vec![StartStep::Welcome]).expect("合法启动序列");
    assert!(plan.has_welcome());
    assert!(plan.commands().is_empty());
}

/// `[welcome, command(x)]` 结构可跑（用一条占位命令；地基阶段不接真实命令）。
#[test]
fn start_flow_with_placeholder_command() {
    let cmd = sousou_core::flow::CommandSpec {
        name: "placeholder".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "占位".into(),
        flow: "placeholder.show".into(),
    };
    let flow = FlowDef {
        id: "placeholder.show".into(),
        steps: vec![FlowStep::Show(sousou_core::flow::ShowStep {
            id: "s".into(),
            next: None,
            buttons: vec![],
        })],
    };
    let engine = FlowEngine::new(vec![cmd], vec![flow], BTreeMap::new()).expect("合法注册");
    assert_eq!(
        engine.first_outcome("placeholder"),
        Some(FlowOutcome::Show { step_id: "s".into() })
    );
    let plan = StartPlan::from_steps(vec![
        StartStep::Welcome,
        StartStep::Command { command: "placeholder".into() },
    ])
    .unwrap();
    assert_eq!(plan.commands(), vec!["placeholder"]);
}

/// 屏幕渲染：主页是单层按钮列表；欢迎屏带文案。
#[test]
fn screens_render_without_telegram() {
    let home = home_screen(&[]);
    assert!(home.buttons.is_empty());
    let welcome = welcome_screen("欢迎", &[]);
    assert_eq!(welcome.text, "欢迎");
}
