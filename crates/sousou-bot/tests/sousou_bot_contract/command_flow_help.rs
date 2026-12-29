//! `/help` 的 scenario（docs/command-subject-contract.md §7 七步验收，§11 步骤 3）：
//! **第一条命令**。
//!
//! 事件序列 → 断言效果序列；不启动 bot、不连 Telegram。
//! 失败分支：未知命令找不到流程；未知 step 取不到结果。

use sousou_bot::commands::registry;
use sousou_bot::flows::FlowOutcome;
use sousou_core::flow::FlowStep;

/// 一条命令能进系统：声明 / 流程 / 默认文案三张表都在，且 flow 解析得到。
#[test]
fn help_is_registered_and_resolves() {
    let engine = registry::engine().expect("注册表可构建");
    let spec = engine.command("help").expect("/help 已注册");
    assert_eq!(spec.flow, "help.show");
    assert_eq!(spec.scope, sousou_core::flow::EntryScope::Bot);
    assert!(!spec.admin_only);

    let flow = engine.flow_for_command("help").expect("help 的 flow 存在");
    assert_eq!(flow.id, "help.show");
    assert_eq!(flow.steps.len(), 1);
    assert_eq!(flow.steps[0].id(), "help");
    assert!(matches!(flow.steps[0], FlowStep::Show(_)));
}

/// scenario：用户发 `/help` → 第 1 步产出 `Show { step_id: "help" }`（一屏静态）。
#[test]
fn scenario_help_first_step_is_show() {
    let engine = registry::engine().unwrap();
    assert_eq!(
        engine.first_outcome("help"),
        Some(FlowOutcome::Show { step_id: "help".into() })
    );
}

/// 默认文案齐全（不改任何编排时 `/help` 就能跑对，§7 DoD）。
#[test]
fn scenario_help_copy_has_defaults() {
    let engine = registry::engine().unwrap();
    let copy = engine.copy_for("help").expect("help 有默认文案");
    assert!(!copy.description.trim().is_empty());
    let step = copy.steps.get("help").expect("step.help 有默认文案");
    assert!(!step.title.trim().is_empty());
    assert!(step.prompt.contains("{品牌}"), "默认文案含品牌占位符（渲染时展开）");
}

/// 失败分支：未知命令取不到流程 / 未知 step 取不到结果。
#[test]
fn failure_branch_unknown_command_or_step_yields_none() {
    let engine = registry::engine().unwrap();
    assert_eq!(engine.first_outcome("nope"), None);
    assert_eq!(engine.outcome_of_step("help", "nope"), None);
    assert!(engine.command("nope").is_none());
    assert!(engine.copy_for("nope").is_none());
}

/// 单步 Show 没有 next：`next_step_id` 返回 None（流程到此结束）。
#[test]
fn help_flow_ends_after_the_single_show_step() {
    let engine = registry::engine().unwrap();
    assert_eq!(engine.next_step_id("help", "help"), None);
}

/// §6 约束 6 / 守卫 6 的运行时对应：`/help` 的 flow 至少有一条 scenario。
///
/// （静态守卫 `every_flow_has_a_scenario` 在 `core_contract` 里扫源码；
///  这里从运行时侧确认这条命令确实带了测试 —— 两处必须都对。）
#[test]
fn help_has_at_least_one_scenario() {
    let engine = registry::engine().unwrap();
    let flow = engine.flow_for_command("help").expect("help 的 flow 存在");
    assert!(!flow.steps.is_empty(), "flow 必须有步骤（否则没有 scenario 可测）");
}
