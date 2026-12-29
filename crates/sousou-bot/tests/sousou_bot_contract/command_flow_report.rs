//! `/report` 的 scenario（docs/command-subject-contract.md §11 步骤 4）：
//! **第二条命令，多步** `Ask` → `Call` → `Done`。
//!
//! 验证「会话在第几步 / 数据跨步 / 端口调用 / 失败分支」；不启动 bot、不连 Telegram。
//! 端口用 FakePort（不碰 IO）。

use std::collections::BTreeMap;
use std::sync::Arc;

use sousou_bot::commands::registry;
use sousou_bot::flows::runner::{
    advance_after_input, call_port, run_first, step_copy,
};
use sousou_bot::flows::FlowOutcome;
use sousou_bot::ports::{FakePort, PortRegistry};
use sousou_core::flow::FlowEffect;
use sousou_core::flow::FlowStep;
use serde_json::Value;

fn ports_with(port: FakePort) -> PortRegistry {
    let mut reg = PortRegistry::new();
    reg.register(Arc::new(port));
    reg
}

/// 声明 + 流程 + 默认文案齐；三步是 Ask → Call → Done。
#[test]
fn report_flow_is_ask_call_done() {
    let engine = registry::engine().unwrap();
    let spec = engine.command("report").expect("/report 已注册");
    assert_eq!(spec.flow, "report.create");
    assert_eq!(spec.scope, sousou_core::flow::FlowScope::Bot);

    let flow = engine.flow_for_command("report").expect("report 的 flow 存在");
    assert_eq!(flow.steps.len(), 3);
    assert!(matches!(flow.steps[0], FlowStep::Ask(_)));
    assert!(matches!(flow.steps[1], FlowStep::Call(_)));
    assert!(matches!(flow.steps[2], FlowStep::Done(_)));
    assert_eq!(flow.steps[0].id(), "ask_target");
    assert_eq!(flow.steps[1].id(), "create");
}

/// scenario 第 1 步：用户发 `/report` → `Ask { step_id: "ask_target" }`（阻塞等输入）。
#[test]
fn scenario_report_asks_for_target() {
    let engine = registry::engine().unwrap();
    let run = run_first(&engine, "report").expect("有第一步");
    assert_eq!(run.outcome, FlowOutcome::Ask { step_id: "ask_target".into() });
    assert_eq!(run.step_id, "ask_target");
    assert!(!run.finished);
}

/// scenario 第 2 步：用户回输入 → 推进到 `Call { action: "report.create" }`。
#[test]
fn scenario_report_advances_to_call_after_input() {
    let engine = registry::engine().unwrap();
    let run = advance_after_input(&engine, "report", "ask_target").expect("有下一步");
    assert_eq!(
        run.outcome,
        FlowOutcome::Call { action: "report.create".into() }
    );
    assert_eq!(run.step_id, "create");
    assert!(!run.finished);
}

/// scenario 第 3 步：调端口 → 推进到 `Done`；成功后流程结束。
#[tokio::test]
async fn scenario_report_call_port_then_done() {
    let engine = registry::engine().unwrap();
    let ports = ports_with(FakePort::new("report.create", FlowEffect::Write).with_data("id", Value::from(7)));
    let inputs = BTreeMap::new();
    let (run, result) = call_port(&engine, &ports, "report", "create", &inputs)
        .await
        .expect("端口已注册");
    assert!(!result.failed);
    assert_eq!(result.get("id"), Some(&Value::from(7)));
    assert_eq!(run.outcome, FlowOutcome::Done);
    assert!(run.finished, "最后一步 → 结束");
}

/// 失败分支：端口失败 → 流程在 `create` 这一步结束（不推进到 Done，可重试）。
#[tokio::test]
async fn failure_branch_port_failure_ends_at_the_call_step() {
    let engine = registry::engine().unwrap();
    let ports = ports_with(FakePort::new("report.create", FlowEffect::Write).failing());
    let (run, result) = call_port(&engine, &ports, "report", "create", &BTreeMap::new())
        .await
        .expect("端口已注册");
    assert!(result.failed);
    assert!(run.finished);
    assert_eq!(run.step_id, "create");
}

/// 失败分支：端口没注册 → `call_port` 返回 None（调用方必须能说「这个动作没端口」）。
#[tokio::test]
async fn failure_branch_missing_port_returns_none() {
    let engine = registry::engine().unwrap();
    let empty = PortRegistry::new();
    let out = call_port(&engine, &empty, "report", "create", &BTreeMap::new()).await;
    assert!(out.is_none());
    // 非 Call 步也不能当 call_port 用
    assert!(call_port(&engine, &empty, "report", "ask_target", &BTreeMap::new()).await.is_none());
}

/// 默认文案齐全：每一步都有 title + prompt（不改任何编排就能跑）。
#[test]
fn scenario_report_copy_has_defaults_for_every_step() {
    let engine = registry::engine().unwrap();
    for step in ["ask_target", "create", "done"] {
        let copy = step_copy(&engine, "report", step)
            .unwrap_or_else(|| panic!("step.{step} 有默认文案"));
        assert!(!copy.title.trim().is_empty(), "step.{step}.title 非空");
        assert!(!copy.prompt.trim().is_empty(), "step.{step}.prompt 非空");
    }
    let copy = engine.copy_for("report").expect("report 有默认文案");
    assert!(!copy.description.trim().is_empty());
}
