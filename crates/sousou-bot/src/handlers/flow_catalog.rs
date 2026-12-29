//! 命令注册表的只读投影（docs/command-subject-contract.md §13.3 左列）。
//!
//! 编排页左列 = **代码注册表**的只读视图：命令清单 → 步骤树 → 步骤上的按钮。
//! 这里只做「代码注册表 → JSON 形状」的纯投影，**不读写 DB**、不做任何编排。
//!
//! 默认文案来自 `CommandCopy`（代码真源）；覆盖值（`copy_override`）由调用方叠加。

use serde::Serialize;

use crate::commands::registry;
use crate::flows::engine::{explicit_next, FlowEngine};
use sousou_core::flow::{
    ButtonBinding, CommandCopy, CommandSpec, EntryScope, FlowDef, FlowStep,
};

/// `GET /api/admin/commands` 的响应。
#[derive(Debug, Clone, Serialize)]
pub struct CommandCatalog {
    pub commands: Vec<CommandRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandRow {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub scope: &'static str,
    pub admin_only: bool,
    pub description: String,
    pub flow_id: String,
    pub steps: Vec<StepRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StepRow {
    pub id: String,
    /// `ask` | `choose` | `show` | `call` | `done`
    pub kind: &'static str,
    pub title: String,
    pub prompt: String,
    pub placeholder: String,
    pub hint: String,
    /// 下一步的 step id（`null` = 流程在此结束）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<ButtonRow>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionRow>,
    /// `Call` 步调的动作 id。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ButtonRow {
    pub id: String,
    pub label: String,
    /// `command` | `url`
    pub binding_kind: &'static str,
    pub binding_ref: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OptionRow {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

fn scope_str(scope: EntryScope) -> &'static str {
    match scope {
        EntryScope::Bot => "bot",
        EntryScope::Group => "group",
        EntryScope::Channel => "channel",
    }
}

fn step_kind(step: &FlowStep) -> &'static str {
    match step {
        FlowStep::Ask(_) => "ask",
        FlowStep::Choose(_) => "choose",
        FlowStep::Show(_) => "show",
        FlowStep::Call(_) => "call",
        FlowStep::Done(_) => "done",
    }
}

/// 把 `CommandSpec` + 它的 flow + 默认话术投影成一行。
///
/// 文案优先级：`CommandCopy` 的默认值（代码真源）；`copy_override` 的叠加
/// 由调用方按 `menu_id` 再做（这里不碰 DB）。
fn command_row(
    engine: &FlowEngine,
    spec: &CommandSpec,
    flow: &FlowDef,
    copy: Option<&CommandCopy>,
) -> CommandRow {
    let steps = flow
        .steps
        .iter()
        .map(|step| {
            let id = step.id().to_string();
            let step_copy = copy.and_then(|c| c.steps.get(&id));
            let next = step_next(flow, step);
            let mut row = StepRow {
                id: id.clone(),
                kind: step_kind(step),
                title: step_copy.map(|c| c.title.clone()).unwrap_or_default(),
                prompt: step_copy.map(|c| c.prompt.clone()).unwrap_or_default(),
                placeholder: step_copy.map(|c| c.placeholder.clone()).unwrap_or_default(),
                hint: step_copy.map(|c| c.hint.clone()).unwrap_or_default(),
                next,
                buttons: Vec::new(),
                options: Vec::new(),
                action: None,
            };
            match step {
                FlowStep::Show(show) => {
                    row.buttons = show
                        .buttons
                        .iter()
                        .map(|b| {
                            let (kind, reference) = match &b.binding {
                                ButtonBinding::Command { command } => ("command", command.clone()),
                                ButtonBinding::Url { url } => ("url", url.clone()),
                            };
                            // label 默认在代码里，可被 `button.<id>.label` 覆盖。
                            let label = copy
                                .and_then(|c| c.buttons.get(&b.id))
                                .cloned()
                                .unwrap_or_else(|| b.label.clone());
                            ButtonRow {
                                id: b.id.clone(),
                                label,
                                binding_kind: kind,
                                binding_ref: reference,
                            }
                        })
                        .collect();
                }
                FlowStep::Choose(choose) => {
                    row.options = choose
                        .options
                        .iter()
                        .map(|o| OptionRow {
                            id: o.id.clone(),
                            label: copy
                                .and_then(|c| c.buttons.get(&o.id))
                                .cloned()
                                .unwrap_or_else(|| o.label.clone()),
                            next: o.next.clone(),
                        })
                        .collect();
                }
                FlowStep::Call(call) => row.action = Some(call.action.clone()),
                FlowStep::Ask(_) | FlowStep::Done(_) => {}
            }
            row
        })
        .collect();
    let description = copy
        .map(|c| c.description.clone())
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| spec.description.clone());
    CommandRow {
        name: spec.name.clone(),
        aliases: spec.aliases.clone(),
        scope: scope_str(spec.scope),
        admin_only: spec.admin_only,
        description,
        flow_id: spec.flow.clone(),
        steps,
    }
}

/// 步骤的下一步 id：显式 `next` 优先，否则顺序落到下一条。
fn step_next(flow: &FlowDef, step: &FlowStep) -> Option<String> {
    if let Some(n) = explicit_next(step) {
        return Some(n.to_string());
    }
    let idx = flow.steps.iter().position(|s| s.id() == step.id())?;
    flow.steps.get(idx + 1).map(|s| s.id().to_string())
}

/// 全量命令（按 `scope` + `name` 排序，编排页左列按 scope 过滤）。
pub fn command_catalog() -> CommandCatalog {
    let engine = registry::engine().expect("flow 注册表必须能构建（§6 约束 1）");
    let mut rows: Vec<CommandRow> = engine
        .commands()
        .filter_map(|spec| {
            let flow = engine.flow_for_command_in_scope(spec.scope, &spec.name)?;
            let copy = engine.copy_for_in_scope(spec.scope, &spec.name);
            Some(command_row(&engine, spec, flow, copy))
        })
        .collect();
    rows.sort_by(|a, b| (a.scope, &a.name).cmp(&(b.scope, &b.name)));
    CommandCatalog { commands: rows }
}
