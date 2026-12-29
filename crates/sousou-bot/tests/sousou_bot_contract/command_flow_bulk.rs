//! §11 步骤 7 批量迁入的 23 条命令 scenario（群管 / 群成员 / 私聊杂项 / 原页面型）。
//!
//! 每条 flow 至少 1 条断言（守卫 6 扫本文件的 flow id 字面量）；不启动 bot、不连 Telegram。

use sousou_bot::commands::registry;
use sousou_bot::flows::engine::FlowEngine;
use sousou_bot::flows::FlowOutcome;
use sousou_core::flow::EntryScope;

fn engine() -> FlowEngine {
    registry::engine().expect("注册表可构建")
}

/// 23 条新 flow 的 id（与 `commands/` 表里的 `flow:` 字面量一一对应）。
const FLOW_IDS: &[&str] = &[
    // 群管 9
    "group.moderation.warn",
    "group.moderation.unwarn",
    "group.moderation.warns",
    "group.moderation.mute",
    "group.moderation.unmute",
    "group.moderation.ban",
    "group.moderation.unban",
    "group.moderation.kick",
    "group.moderation.delete",
    // 群成员 3
    "group.member.verify.flow",
    "group.member.mygroup.flow",
    "search.query.flow",
    // 私聊/群杂项 3
    "bot.submit.create.flow",
    "bot.system.cancel_input.flow",
    "group.system.cancel_input.flow",
    // 原页面型 8（§9：Show/Choose 流程 + 端口）
    "bot.hotkeys.choose",
    "bot.rank.choose",
    "bot.key.choose",
    "bot.invite.query",
    "bot.recharge.choose",
    "bot.privacy.show",
    "group.config.open",
    "channel.config.open",
];

/// 每条 flow 都能在引擎里查到，且第一步产出一个非 Done 的 outcome。
#[test]
fn every_bulk_flow_resolves_to_a_first_outcome() {
    let e = engine();
    for id in FLOW_IDS {
        let flow = e.flow(id).unwrap_or_else(|| panic!("flow `{id}` 不在引擎里"));
        assert!(!flow.steps.is_empty(), "flow `{id}` 没有步骤");
        assert!(
            !matches!(sousou_bot::flows::engine::step_outcome(&flow.steps[0]), FlowOutcome::Done),
            "flow `{id}` 第一步不该是 Done"
        );
    }
}

/// 群管 9 条：scope=Group、全部是 Call（群管动作）+ Done；admin_only 与旧表一致。
#[test]
fn group_moderation_commands_are_call_flows() {
    let e = engine();
    let cases = [
        ("warn", true),
        ("unwarn", true),
        ("warns", false),
        ("mute", true),
        ("unmute", true),
        ("ban", true),
        ("unban", true),
        ("kick", true),
        ("del", true),
    ];
    for (name, admin_only) in cases {
        let spec = e
            .command_in_scope(EntryScope::Group, name)
            .unwrap_or_else(|| panic!("群管命令 `{name}` 未注册"));
        assert_eq!(spec.admin_only, admin_only, "{name}.admin_only");
        let flow = e.flow_for_command_in_scope(EntryScope::Group, name).unwrap();
        assert!(
            matches!(
                sousou_bot::flows::engine::step_outcome(&flow.steps[0]),
                FlowOutcome::Call { .. }
            ),
            "{name} 第一步应为 Call"
        );
    }
}

/// 群成员 3 条：verify / mygroup 无别名；search 带别名 s / so。
#[test]
fn group_member_commands_and_search_aliases() {
    let e = engine();
    let search = e
        .command_in_scope(EntryScope::Group, "search")
        .expect("search 已注册");
    assert_eq!(search.aliases, vec!["s".to_string(), "so".to_string()]);
    assert!(e.command_in_scope(EntryScope::Group, "verify").is_some());
    assert!(e.command_in_scope(EntryScope::Group, "mygroup").is_some());
}

/// 同名不同 scope：config（群 admin_only=true / 频道 false），cancel（私聊 / 群）各两条。
#[test]
fn same_name_different_scope_commands_both_exist() {
    let e = engine();
    let group_cfg = e.command_in_scope(EntryScope::Group, "config").unwrap();
    let channel_cfg = e.command_in_scope(EntryScope::Channel, "config").unwrap();
    assert!(group_cfg.admin_only);
    assert!(!channel_cfg.admin_only);

    assert!(e.command_in_scope(EntryScope::Bot, "cancel").is_some());
    assert!(e.command_in_scope(EntryScope::Group, "cancel").is_some());
    // 两条 cancel 的 flow 不同（bot.system.* vs group.system.*）
    assert_ne!(
        e.flow_for_command_in_scope(EntryScope::Bot, "cancel").unwrap().id,
        e.flow_for_command_in_scope(EntryScope::Group, "cancel").unwrap().id
    );
}

/// 原页面型 8 条：按 §9 迁移表定形（Choose/Show + 端口调用），且每步有默认文案。
#[test]
fn page_derived_commands_are_flows_with_copy() {
    let e = engine();
    let cases: &[(EntryScope, &str)] = &[
        (EntryScope::Bot, "hotkeys"),
        (EntryScope::Bot, "rank"),
        (EntryScope::Bot, "key"),
        (EntryScope::Bot, "invite"),
        (EntryScope::Bot, "recharge"),
        (EntryScope::Bot, "privacy"),
        (EntryScope::Group, "config"),
        (EntryScope::Channel, "config"),
    ];
    for (scope, name) in cases {
        let flow = e
            .flow_for_command_in_scope(*scope, name)
            .unwrap_or_else(|| panic!("{scope:?}/{name} 无 flow"));
        // 首步是「等用户选」或「一屏展示」或「直接调端口」——三种都可。
        let first = sousou_bot::flows::engine::step_outcome(&flow.steps[0]);
        assert!(
            matches!(
                first,
                FlowOutcome::Show { .. } | FlowOutcome::Choose { .. } | FlowOutcome::Call { .. }
            ),
            "{name} 首步应为 Show/Choose/Call，实际 {first:?}"
        );
        let copy = e
            .copy_for_in_scope(*scope, name)
            .unwrap_or_else(|| panic!("{scope:?}/{name} 无默认文案"));
        let first_id = flow.steps[0].id();
        let step = copy
            .steps
            .get(first_id)
            .unwrap_or_else(|| panic!("{name}.{first_id} 无默认文案"));
        assert!(!step.prompt.trim().is_empty(), "{name}.{first_id}.prompt 非空");
    }
}

/// 23 条新命令都有默认文案（步进文案 key 用 `scope:name`）。
#[test]
fn every_bulk_flow_has_default_copy() {
    let e = engine();
    for id in FLOW_IDS {
        assert!(e.flow(id).is_some(), "flow `{id}` 不在引擎里");
        // 找到指向该 flow 的命令，检查它的 copy 存在。
        let cmd = e.commands().find(|c| c.flow == *id).expect("flow 有命令");
        assert!(
            e.copy_for(&cmd.name).is_some(),
            "`{}` 的 flow `{id}` 缺默认文案",
            cmd.name
        );
    }
}

/// S3：`/withdraw` 的 flow（`Ask(amount) → Ask(address) → Call → Done`）——
/// 按 §9「提现 = 命令 + 流程（published: false，按钮触发）」，两个输入步在代码骨架里。
#[tokio::test]
async fn withdraw_flow_asks_two_inputs_then_calls_once() {
    use sousou_bot::commands::withdraw;
    use sousou_bot::flows::{advance_after_input, call_port, run_first};
    use sousou_bot::ports::{FakePort, PortCtx, PortRegistry};

    let e = engine();
    assert_eq!(withdraw::command().name, "withdraw");
    assert_eq!(e.flow("bot.withdraw.request").map(|f| f.steps.len()), Some(4));

    // Ask(amount) → Ask(address)
    let mut s = sousou_core::flow::store::FlowSession {
        id: 1,
        menu_id: 1,
        revision_id: 1,
        user_id: 42,
        chat_id: 42,
        command: "withdraw".into(),
        step_id: String::new(),
        data: serde_json::json!({}),
        status: "active".into(),
        expires_at: chrono::Utc::now(),
    };
    let run = run_first(&e, "withdraw").expect("withdraw 有 flow");
    assert_eq!(run.outcome, FlowOutcome::Ask { step_id: "amount".into() }, "首步应问金额");
    let run = advance_after_input(&e, &mut s, "amount", serde_json::json!(10)).unwrap();
    assert_eq!(run.outcome, FlowOutcome::Ask { step_id: "address".into() });
    let run = advance_after_input(&e, &mut s, "address", serde_json::json!("T123")).unwrap();
    assert_eq!(
        run.outcome,
        FlowOutcome::Call { action: "wallet.withdraw.request".into() }
    );
    assert_eq!(s.data.get("amount"), Some(&serde_json::json!(10)));
    assert_eq!(s.data.get("address"), Some(&serde_json::json!("T123")));

    // Call → Done（端口注册后）
    let mut reg = PortRegistry::new();
    reg.register(std::sync::Arc::new(FakePort::new(
        "wallet.withdraw.request",
        sousou_core::flow::ActionEffect::Write,
    )));
    let (run, _) = call_port(&e, &reg, &PortCtx::default(), "withdraw", "request", &Default::default())
        .await
        .expect("端口已注册");
    assert_eq!(run.outcome, FlowOutcome::Done);
    assert!(run.finished);
}

/// S3：`merged_inputs` —— 多步 flow 走到 `Call` 时，把 session 里攒的输入摊平成
/// action 字段名（step id == 字段名），保证 7 步 adsorder 的 `Call` 能拿到所有值。
#[test]
fn merged_inputs_flattens_session_steps_for_call() {
    use sousou_bot::flows::merged_inputs;
    let s = sousou_core::flow::store::FlowSession {
        id: 1,
        menu_id: 1,
        revision_id: 1,
        user_id: 42,
        chat_id: 42,
        command: "adsorder".into(),
        step_id: "submit".into(),
        data: serde_json::json!({
            "title": "广告标题",
            "url": "https://example.com",
            "keyword": "kw",
            "match_mode": "broad",
            "target_chat": "@chan",
            "content": "文案",
            "confirm": true,
            "nested": {"amount": 100}
        }),
        status: "active".into(),
        expires_at: chrono::Utc::now(),
    };
    let m = merged_inputs(&s);
    assert_eq!(m.get("title"), Some(&serde_json::json!("广告标题")));
    assert_eq!(m.get("match_mode"), Some(&serde_json::json!("broad")));
    assert_eq!(m.get("amount"), Some(&serde_json::json!(100)), "对象值要展开到顶层");
    assert_eq!(m.get("confirm"), Some(&serde_json::json!(true)));
}

/// S4：别名路由（§1「别名只参与路由」）——`/s`、`/so` 解析到 `search`。
#[test]
fn alias_resolves_to_the_canonical_command_in_scope() {
    let e = engine();
    let by_alias = e
        .resolve_in_scope(EntryScope::Group, "s")
        .expect("别名 s 应解析到 search");
    assert_eq!(by_alias.name, "search");
    let by_alias2 = e
        .resolve_in_scope(EntryScope::Group, "so")
        .expect("别名 so 应解析到 search");
    assert_eq!(by_alias2.name, "search");
    // 正名照旧
    assert_eq!(
        e.resolve_in_scope(EntryScope::Group, "search").map(|c| c.name.as_str()),
        Some("search")
    );
    // 别名只在它注册的那个 scope 生效；别的 scope 查不到。
    assert!(e.resolve_in_scope(EntryScope::Bot, "s").is_none());
    // 未知名 → None
    assert!(e.resolve_in_scope(EntryScope::Bot, "nope").is_none());
}

/// S4：`flow_runtime::handles` 的分发判据——只有注册表里查得到的命令才归新引擎。
#[test]
fn flow_runtime_handles_only_registered_commands() {
    use sousou_bot::handlers::flow_runtime::handles;
    assert!(handles(EntryScope::Bot, "help"));
    assert!(handles(EntryScope::Bot, "report"));
    assert!(handles(EntryScope::Group, "warn"));
    assert!(handles(EntryScope::Group, "config"));
    assert!(handles(EntryScope::Channel, "config"));
    assert!(handles(EntryScope::Group, "s"), "别名也算接管");
    assert!(!handles(EntryScope::Bot, "warn"), "群命令不该在私聊接管");
    assert!(!handles(EntryScope::Bot, "nope"));
}

/// S6：`/clone` flow（`Call(bot.clone.help)` → `Done`）——深链落点从旧页面 `clone.bot`
/// 改成一条命令 + flow（§5.1 规则 4：带 payload 的深链走各自逻辑）。
#[tokio::test]
async fn clone_flow_calls_help_action_then_done() {
    use sousou_bot::commands::clone;
    use sousou_bot::flows::{call_port, run_first};
    use sousou_bot::ports::{FakePort, PortCtx, PortRegistry};

    let e = engine();
    assert_eq!(clone::command().name, "clone");
    assert_eq!(clone::flow().id, "bot.clone.help");
    let run = run_first(&e, "clone").expect("clone 有 flow");
    assert_eq!(
        run.outcome,
        FlowOutcome::Call { action: "bot.clone.help".into() }
    );
    let mut reg = PortRegistry::new();
    reg.register(std::sync::Arc::new(FakePort::new(
        "bot.clone.help",
        sousou_core::flow::ActionEffect::Read,
    )));
    let (run, _) = call_port(&e, &reg, &PortCtx::default(), "clone", "help", &Default::default())
        .await
        .expect("端口已注册");
    assert_eq!(run.outcome, FlowOutcome::Done);
    assert!(run.finished);
}
