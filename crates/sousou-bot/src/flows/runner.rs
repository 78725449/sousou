//! 多步流程推进器（docs/command-subject-contract.md §1 ③、§7）。
//!
//! **通用 runner，不含任何具体命令**：接住用户输入 → 写进 session.data →
//! 按 `FlowDef.steps` 推进到下一步 → 产 `FlowOutcome`。会话只走 `FlowSessionStore`，
//! 流程骨架只从 `FlowEngine`（代码注册表）读。
//!
//! 依赖方向：`entry → commands → flows → ports`；本模块不知道 render 存在。

use std::collections::BTreeMap;

use serde_json::Value;
use sousou_core::flow::store::FlowSession;
use sousou_core::flow::{FlowOutcome, FlowStep};

use crate::flows::engine::{explicit_next, step_outcome, FlowEngine};
use crate::ports::PortRegistry;

/// 流程跑了什么（一次推进的结果）。
#[derive(Debug, Clone, PartialEq)]
pub struct FlowRun {
    /// 当前步骤产出的中性结果。
    pub outcome: FlowOutcome,
    /// 已经走到的 step id（空 = 没走）。
    pub step_id: String,
    /// 是否结束（`Done` 或没有下一步）。
    pub finished: bool,
}

/// 从某个 step 出发、推进流程（不执行 `Call`——`Call` 由 `step_once` 执行）。
///
/// 返回当前步的 outcome；`finished = true` 时调用方把 session 置 `done`。
pub fn run_from(engine: &FlowEngine, command: &str, step_id: &str) -> Option<FlowRun> {
    let outcome = engine.outcome_of_step(command, step_id)?;
    let finished = matches!(outcome, FlowOutcome::Done)
        || engine.next_step_id(command, step_id).is_none();
    Some(FlowRun { outcome, step_id: step_id.to_string(), finished })
}

/// 第一步：从 flow 的第一个 step 开始跑。
pub fn run_first(engine: &FlowEngine, command: &str) -> Option<FlowRun> {
    let flow = engine.flow_for_command(command)?;
    let first = flow.steps.first()?;
    let step_id = first.id().to_string();
    let outcome = step_outcome(first);
    let finished = matches!(outcome, FlowOutcome::Done)
        || engine.next_step_id(command, &step_id).is_none();
    Some(FlowRun { outcome, step_id, finished })
}

/// 把用户输入写进 `session.data`（按当前 step id 存）。
///
/// 然后推进到下一步：返回「下一步的 outcome」。
/// 如果当前步没有下一步 → `Finished`。
pub fn advance_after_input(
    engine: &FlowEngine,
    command: &str,
    step_id: &str,
) -> Option<FlowRun> {
    let next = engine.next_step_id(command, step_id)?;
    run_from(engine, command, &next)
}

/// 执行一个 `Call` 步：从 `PortRegistry` 找端口 → 调它 → 返回中性结果。
///
/// 端口缺失 → `FlowRun { outcome: Done, finished: true }` 且 `step_id` 保留
/// （调用方可据此报错）。失败（`failed`）同样返回 `Done`。
pub async fn call_port(
    engine: &FlowEngine,
    ports: &PortRegistry,
    command: &str,
    step_id: &str,
    inputs: &BTreeMap<String, Value>,
) -> Option<(FlowRun, crate::ports::PortResult)> {
    let outcome = engine.outcome_of_step(command, step_id)?;
    let FlowOutcome::Call { action } = &outcome else {
        return None;
    };
    let port = ports.get(action)?;
    let result = port.call(inputs).await;
    let next = engine.next_step_id(command, step_id);
    let (outcome, next_step, finished) = match next {
        Some(n) if !result.failed => {
            let next_outcome = engine.outcome_of_step(command, &n)?;
            let done = matches!(next_outcome, FlowOutcome::Done)
                || engine.next_step_id(command, &n).is_none();
            (next_outcome, n, done)
        }
        _ => (FlowOutcome::Done, step_id.to_string(), true),
    };
    Some((
        FlowRun { outcome, step_id: next_step, finished },
        result,
    ))
}

/// 当前 step 的默认文案（`step.<id>.*`）：title / prompt / hint。
///
/// 编排覆盖（DB）不在这里合并——地基阶段只取代码里的默认值。
pub fn step_copy<'a>(
    engine: &'a FlowEngine,
    command: &str,
    step_id: &str,
) -> Option<&'a sousou_core::flow::StepCopy> {
    engine.copy_for(command)?.steps.get(step_id)
}

/// 判断一个 step 是不是需要等用户输入（`Ask` / `Choose`）。
pub fn is_waiting_step(step: &FlowStep) -> bool {
    matches!(step, FlowStep::Ask(_) | FlowStep::Choose(_))
}

/// 推进后把结果写回 session（`step_id` / `data` / `status`）。
pub fn apply_run(session: &mut FlowSession, run: &FlowRun) {
    session.step_id = run.step_id.clone();
    if run.finished {
        let done = sousou_core::flow::SessionStatus::Done.as_str().to_string();
        session.status = done;
    }
}

/// 给 `Call` 步准备输入：session.data 里的值（同名 key）优先。
pub fn call_inputs(session: &FlowSession) -> BTreeMap<String, Value> {
    session
        .data
        .as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

/// 让 `FlowStep` 的显式 next 优先（供调用方决定分支）。
pub fn next_of(step: &FlowStep) -> Option<&str> {
    explicit_next(step)
}
