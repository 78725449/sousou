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

/// 把用户输入写进 `session.data`（按当前 step id 存），再推进到下一步。
///
/// `session.data` 形状：`{ "<step_id>": <输入> }`（多步各自一份，互不覆盖）。
/// 返回「下一步的 outcome」；当前步没有下一步 → `None`。
///
/// 若当前步是 **`Choose`**：按选项 id / label 命中该选项的 `next` 走分支
/// （没命中 → 走 `Choose.next` 或顺序下一步）。
pub fn advance_after_input(
    engine: &FlowEngine,
    session: &mut FlowSession,
    step_id: &str,
    input: Value,
) -> Option<FlowRun> {
    store_step_input(session, step_id, input);
    let command = session.command.clone();
    let next = next_step_for_input(engine, &command, step_id, session.data.get(step_id))?;
    run_from(engine, &command, &next)
}

/// 按当前步（尤其 `Choose`）与已存输入决定「下一步去哪」。
///
/// - `Choose`：输入 = 选项 id 或 label → 用该选项的 `next`；
///   没命中 → 用 `Choose.next`（若有），否则顺序下一步。
/// - 其它步：`next_step_id`（显式 next 或顺序下一步）。
pub fn next_step_for_input(
    engine: &FlowEngine,
    command: &str,
    step_id: &str,
    input: Option<&Value>,
) -> Option<String> {
    let flow = engine.flow_for_command(command)?;
    let step = flow.steps.iter().find(|s| s.id() == step_id)?;
    if let sousou_core::flow::FlowStep::Choose(choose) = step {
        let picked = input.and_then(|v| v.as_str()).map(|s| s.trim().to_string());
        if let Some(picked) = picked.as_deref() {
            if let Some(opt) = choose
                .options
                .iter()
                .find(|o| o.id == picked || o.label == picked)
            {
                if let Some(next) = &opt.next {
                    return Some(next.clone());
                }
            }
        }
        return choose
            .next
            .clone()
            .or_else(|| engine.next_step_id(command, step_id));
    }
    engine.next_step_id(command, step_id)
}

/// 把某一步的输入写进 `session.data`：`{ "<step_id>": <input> }`。
///
/// `data` 不是 object（脏数据）→ 重置成 object 再写。
pub fn store_step_input(session: &mut FlowSession, step_id: &str, input: Value) {
    if !session.data.is_object() {
        session.data = serde_json::json!({});
    }
    if let Some(obj) = session.data.as_object_mut() {
        obj.insert(step_id.to_string(), input);
    }
}

/// 执行一个 `Call` 步：从 `PortRegistry` 找端口 → 调它 → 返回中性结果。
///
/// 端口缺失 → `FlowRun { outcome: Done, finished: true }` 且 `step_id` 保留
/// （调用方可据此报错）。失败（`failed`）同样返回 `Done`。
/// 一次 `Call` 的入参：把整条 session 攒下的输入**摊平**成 action 的字段
/// （`Ask` 存的是 `{ "<step>": <value> }`，但 action 的输入 schema 用字段名，
/// 例如 `amount` / `address` / `title`——它们正好等于 step id）。
///
/// 规则：每个 step 的标量值直接作为同名字段；对象值展开到顶层；
/// 后写的覆盖先写的（同名字段以较晚的步骤为准）。
pub fn merged_inputs(session: &FlowSession) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    if let Some(obj) = session.data.as_object() {
        for (step, val) in obj {
            match val {
                Value::Object(inner) => {
                    for (k, v) in inner {
                        out.insert(k.clone(), v.clone());
                    }
                }
                other => {
                    out.insert(step.clone(), other.clone());
                }
            }
        }
    }
    out
}

pub async fn call_port(
    engine: &FlowEngine,
    ports: &PortRegistry,
    ctx: &crate::ports::PortCtx,
    command: &str,
    step_id: &str,
    inputs: &BTreeMap<String, Value>,
) -> Option<(FlowRun, crate::ports::PortResult)> {
    let outcome = engine.outcome_of_step(command, step_id)?;
    let FlowOutcome::Call { action } = &outcome else {
        return None;
    };
    let port = ports.get(action)?;
    let result = port.call(ctx, inputs).await;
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

/// 给 `Call` 步准备输入：`session.data` 里「上一步存的输入」展平。
///
/// `data` 是 `{ "<step_id>": <input> }`；`Call` 需要的入参就是最近一步输入的
/// 那份 object（若是 object），否则空。
pub fn call_inputs(session: &FlowSession, step_id: &str) -> BTreeMap<String, Value> {
    session
        .data
        .get(step_id)
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

/// 整条会话里已收集的输入（`data` 的每一维按 step id 摊平）。
///
/// `Choose` 之后接 `Call` 时用：选项值在 `data["<choose_step>"]`，
/// `Call` 的入参往往还要和前后步的值一起看。
pub fn all_inputs(session: &FlowSession) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    if let Some(obj) = session.data.as_object() {
        for (step, val) in obj {
            out.insert(step.clone(), val.clone());
            if let Some(inner) = val.as_object() {
                for (k, v) in inner {
                    out.entry(k.clone()).or_insert_with(|| v.clone());
                }
            }
        }
    }
    out
}

/// 上一步（`step_id` 之前那步）存的输入——`Call` 常要读它。
pub fn previous_step_input(session: &FlowSession, step_id: &str) -> Option<Value> {
    session.data.get(step_id).cloned()
}

/// 让 `FlowStep` 的显式 next 优先（供调用方决定分支）。
pub fn next_of(step: &FlowStep) -> Option<&str> {
    explicit_next(step)
}
