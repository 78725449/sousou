//! 广告下单（`adsorder`）的 scenario（docs/command-subject-contract.md §11 步骤 5）：
//! **第三条命令，7 步状态机**（Ask / Choose / Show / Call / Done 都用到了）。
//!
//! 验证「全 7 步顺序」「Choose 分支（填关键词 vs 全站）」「端口调用」「失败分支」；
//! 不启动 bot、不连 Telegram。

use std::collections::BTreeMap;
use std::sync::Arc;

use sousou_bot::commands::registry;
use sousou_bot::flows::runner::{
    advance_after_input, call_port, next_step_for_input, run_first, step_copy,
};
use sousou_bot::flows::FlowOutcome;
use sousou_bot::ports::{FakePort, PortCtx, PortRegistry};
use serde_json::Value;
use sousou_core::flow::store::FlowSession;
use sousou_core::flow::ActionEffect;

fn session() -> FlowSession {
    FlowSession {
        id: 1,
        menu_id: 1,
        revision_id: 1,
        user_id: 42,
        chat_id: 42,
        command: "adsorder".into(),
        step_id: String::new(),
        data: serde_json::json!({}),
        status: "active".into(),
        expires_at: chrono::Utc::now(),
    }
}

/// 骨架：9 步（7 个输入 + confirm(Show) + submit(Call) + done(Done)）。
#[test]
fn ads_order_flow_has_seven_input_steps_then_call_then_done() {
    let engine = registry::engine().unwrap();
    let flow = engine.flow_for_command("adsorder").expect("adsorder 的 flow 存在");
    assert_eq!(flow.id, "ads.order");
    let ids: Vec<&str> = flow.steps.iter().map(|s| s.id()).collect();
    assert_eq!(
        ids,
        vec![
            "slot_id", "title", "url", "keyword", "match_mode", "target_chat", "content", "confirm",
            "submit", "done"
        ]
    );
}

/// scenario：`/adsorder` 第一步是 Ask slot_id（广告位 id 是动作的必填输入）。
#[test]
fn scenario_first_step_asks_title() {
    let engine = registry::engine().unwrap();
    let run = run_first(&engine, "adsorder").expect("有第一步");
    assert_eq!(run.outcome, FlowOutcome::Ask { step_id: "slot_id".into() });
    assert_eq!(run.step_id, "slot_id");
    assert!(!run.finished);
}

/// scenario：title → url → keyword（Ask 链按 next 顺序推进）。
#[test]
fn scenario_linear_ask_chain() {
    let engine = registry::engine().unwrap();
    let mut s = session();
    let run = advance_after_input(&engine, &mut s, "title", Value::from("广告标题")).unwrap();
    assert_eq!(run.outcome, FlowOutcome::Ask { step_id: "url".into() });
    let run = advance_after_input(&engine, &mut s, "url", Value::from("https://example.com")).unwrap();
    assert_eq!(run.outcome, FlowOutcome::Choose { step_id: "keyword".into() });
    assert_eq!(s.data.get("title"), Some(&Value::from("广告标题")));
    assert_eq!(s.data.get("url"), Some(&Value::from("https://example.com")));
}

/// Choose 分支 A：选「填写关键词」→ 走 match_mode。
#[test]
fn scenario_choose_keyword_goes_to_match_mode() {
    let engine = registry::engine().unwrap();
    let next = next_step_for_input(&engine, "adsorder", "keyword", Some(&Value::from("keyword")));
    assert_eq!(next.as_deref(), Some("match_mode"));
    // 用 label 也能命中
    let next = next_step_for_input(&engine, "adsorder", "keyword", Some(&Value::from("填写关键词")));
    assert_eq!(next.as_deref(), Some("match_mode"));
}

/// Choose 分支 B：选「全站投放」→ 直接跳 target_chat（跳过 match_mode）。
#[test]
fn scenario_choose_sitewide_skips_match_mode() {
    let engine = registry::engine().unwrap();
    let next = next_step_for_input(&engine, "adsorder", "keyword", Some(&Value::from("sitewide")));
    assert_eq!(next.as_deref(), Some("target_chat"));
}

/// Choose 分支 C：没命中任何选项 → 走 Choose.next（默认 target_chat）。
#[test]
fn scenario_choose_unknown_falls_back_to_next() {
    let engine = registry::engine().unwrap();
    let next = next_step_for_input(&engine, "adsorder", "keyword", Some(&Value::from("乱写的")));
    assert_eq!(next.as_deref(), Some("target_chat"));
    let next = next_step_for_input(&engine, "adsorder", "keyword", None);
    assert_eq!(next.as_deref(), Some("target_chat"));
}

/// 2026-12-30：`Choose` 步的选项能被「按 option id 作答」推进（`o:<id>` 回调走的就是这条路）。
#[test]
fn scenario_choose_option_id_answer_advances_the_flow() {
    let engine = registry::engine().unwrap();
    let mut s = session();
    // 先走到 keyword（Choose）那一步。
    let _ = advance_after_input(&engine, &mut s, "title", Value::from("广告标题")).unwrap();
    let run = advance_after_input(&engine, &mut s, "url", Value::from("https://example.com")).unwrap();
    assert_eq!(run.outcome, FlowOutcome::Choose { step_id: "keyword".into() });
    // 点「全站投放」按钮 = 把 option id `sitewide` 当答案喂回来。
    let run = advance_after_input(&engine, &mut s, "keyword", Value::from("sitewide")).unwrap();
    assert_eq!(run.outcome, FlowOutcome::Ask { step_id: "target_chat".into() });
    assert_eq!(s.data.get("keyword"), Some(&Value::from("sitewide")));
}

/// match_mode 是 Choose：模糊 / 精确都去 target_chat。
#[test]
fn scenario_match_mode_choose_both_go_to_target_chat() {
    let engine = registry::engine().unwrap();
    for pick in ["broad", "exact", "模糊匹配", "精确匹配"] {
        let next = next_step_for_input(&engine, "adsorder", "match_mode", Some(&Value::from(pick)));
        assert_eq!(next.as_deref(), Some("target_chat"), "pick={pick}");
    }
}

/// 后段：target_chat → content → confirm(Show) → submit(Call) → done。
#[test]
fn scenario_tail_asks_show_and_call() {
    let engine = registry::engine().unwrap();
    let mut s = session();
    let run = advance_after_input(&engine, &mut s, "target_chat", Value::from("@chan")).unwrap();
    assert_eq!(run.outcome, FlowOutcome::Ask { step_id: "content".into() });
    let run = advance_after_input(&engine, &mut s, "content", Value::from("文案")).unwrap();
    assert_eq!(run.outcome, FlowOutcome::Show { step_id: "confirm".into() });
    let run = advance_after_input(&engine, &mut s, "confirm", Value::from(true)).unwrap();
    assert_eq!(
        run.outcome,
        FlowOutcome::Call { action: "ads.order.create".into() }
    );
    assert_eq!(run.step_id, "submit");
}

/// 端口调用：submit 调 `ads.order.create` → 成功后 Done。
#[tokio::test]
async fn scenario_submit_calls_port_then_done() {
    let engine = registry::engine().unwrap();
    let ctx = PortCtx::default();
    let mut reg = PortRegistry::new();
    reg.register(Arc::new(
        FakePort::new("ads.order.create", ActionEffect::Write).with_data("order_id", Value::from(9)),
    ));
    let (run, result) = call_port(&engine, &reg, &ctx, "adsorder", "submit", &BTreeMap::new())
        .await
        .expect("端口已注册");
    assert!(!result.failed);
    assert_eq!(result.get("order_id"), Some(&Value::from(9)));
    assert_eq!(run.outcome, FlowOutcome::Done);
    assert!(run.finished);
}

/// 失败分支：端口失败 → 停在 submit、流程结束（不推进到 done）。
#[tokio::test]
async fn failure_branch_port_failure_stops_at_submit() {
    let engine = registry::engine().unwrap();
    let ctx = PortCtx::default();
    let mut reg = PortRegistry::new();
    reg.register(Arc::new(FakePort::new("ads.order.create", ActionEffect::Write).failing()));
    let (run, result) = call_port(&engine, &reg, &ctx, "adsorder", "submit", &BTreeMap::new())
        .await
        .expect("端口已注册");
    assert!(result.failed);
    assert_eq!(run.step_id, "submit");
    assert!(run.finished);
}

/// 失败分支：端口没注册 → call_port 返回 None（调用方要能报「这个动作没端口」）。
#[tokio::test]
async fn failure_branch_missing_port_returns_none() {
    let engine = registry::engine().unwrap();
    let ctx = PortCtx::default();
    let empty = PortRegistry::new();
    let out = call_port(&engine, &empty, &ctx, "adsorder", "submit", &BTreeMap::new()).await;
    assert!(out.is_none());
}

/// 默认文案齐全：9 个 step 都有 title + prompt；4 个选择按钮 label 有默认值。
#[test]
fn scenario_ads_order_copy_has_defaults() {
    let engine = registry::engine().unwrap();
    for step in [
        "slot_id", "title", "url", "keyword", "match_mode", "target_chat", "content", "confirm",
        "submit", "done",
    ] {
        let copy = step_copy(&engine, "adsorder", step)
            .unwrap_or_else(|| panic!("step.{step} 有默认文案"));
        assert!(!copy.title.trim().is_empty(), "step.{step}.title 非空");
        assert!(!copy.prompt.trim().is_empty(), "step.{step}.prompt 非空");
    }
    let copy = engine.copy_for("adsorder").expect("adsorder 有默认文案");
    for key in [
        "keyword.sitewide",
        "keyword.keyword",
        "match_mode.broad",
        "match_mode.exact",
    ] {
        assert!(copy.buttons.contains_key(key), "button.{key}.label 有默认值");
    }
}
