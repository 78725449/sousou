//! 流程骨架自检（`FlowDef` 的结构规则）——docs/command-subject-contract.md §1 ③、§6。
//!
//! 在 `core` 里（纯数据规则），`core_contract` 的守卫直接测它。

use std::collections::BTreeSet;

use super::{FlowDef, FlowOutcome, FlowStep};

/// 校验一条流程骨架：
/// - `id` 非空；
/// - `steps` 非空；
/// - 每个 step 的 `id` 非空且唯一；
/// - 每个显式 `next` 必须指向本流程里的另一个 step；
/// - `Call` 的 `action` 非空。
///
/// 返回 `Err(原因列表)`；空 = 合法。
pub fn validate_flow(flow: &FlowDef) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    if flow.id.trim().is_empty() {
        errors.push("flow.id 不能为空".to_string());
    }
    if flow.steps.is_empty() {
        errors.push(format!("flow `{}` 没有步骤", flow.id));
        return Err(errors);
    }

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for step in &flow.steps {
        let id = step.id();
        if id.trim().is_empty() {
            errors.push(format!("flow `{}` 有步骤缺 id", flow.id));
            continue;
        }
        if !seen.insert(id) {
            errors.push(format!("flow `{}` 的 step id `{id}` 重复", flow.id));
        }
        if let FlowStep::Call(c) = step {
            if c.action.trim().is_empty() {
                errors.push(format!("flow `{}` 的 `{id}` 是 Call 但没有 action", flow.id));
            }
        }
        if let FlowStep::Show(s) = step {
            let mut seen_btn: BTreeSet<&str> = BTreeSet::new();
            for b in &s.buttons {
                if b.id.trim().is_empty() {
                    errors.push(format!("flow `{}` 的 `{id}` 有按钮缺 id", flow.id));
                    continue;
                }
                if !seen_btn.insert(b.id.as_str()) {
                    errors.push(format!("flow `{}` 的 `{id}` 按钮 id `{}` 重复", flow.id, b.id));
                }
                match &b.binding {
                    super::ButtonBinding::Command { command } if command.trim().is_empty() => {
                        errors.push(format!(
                            "flow `{}` 的 `{id}` 按钮 `{}` 指向空命令",
                            flow.id, b.id
                        ));
                    }
                    super::ButtonBinding::Url { url }
                        if !url.starts_with("http://") && !url.starts_with("https://") =>
                    {
                        errors.push(format!(
                            "flow `{}` 的 `{id}` 按钮 `{}` 的 url 非 http(s)",
                            flow.id, b.id
                        ));
                    }
                    _ => {}
                }
            }
        }
    }
    let ids: BTreeSet<&str> = flow.steps.iter().map(|s| s.id()).collect();
    for step in &flow.steps {
        if let Some(next) = explicit_next(step) {
            if next == step.id() {
                errors.push(format!("flow `{}` 的 `{}` next 指向自己", flow.id, step.id()));
            } else if !ids.contains(next) {
                errors.push(format!(
                    "flow `{}` 的 `{}` next 指向不存在的 step `{next}`",
                    flow.id,
                    step.id()
                ));
            }
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

fn explicit_next(step: &FlowStep) -> Option<&str> {
    match step {
        FlowStep::Ask(s) => s.next.as_deref(),
        FlowStep::Choose(s) => s.next.as_deref(),
        FlowStep::Show(s) => s.next.as_deref(),
        FlowStep::Call(s) => s.next.as_deref(),
        FlowStep::Done(_) => None,
    }
}

/// 一个 `FlowOutcome` 是否表示「跑完了」（Done）。
pub fn is_terminal(outcome: &FlowOutcome) -> bool {
    matches!(outcome, FlowOutcome::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{AskStep, CallStep, ShowStep};

    fn flow(steps: Vec<FlowStep>) -> FlowDef {
        FlowDef { id: "f".into(), steps }
    }

    #[test]
    fn valid_flow_passes() {
        let f = flow(vec![
            FlowStep::Ask(AskStep { id: "a".into(), next: Some("b".into()) }),
            FlowStep::Show(ShowStep { id: "b".into(), next: None, buttons: vec![] }),
        ]);
        assert!(validate_flow(&f).is_ok());
    }

    #[test]
    fn duplicate_step_id_is_rejected() {
        let f = flow(vec![
            FlowStep::Show(ShowStep { id: "a".into(), next: None, buttons: vec![] }),
            FlowStep::Show(ShowStep { id: "a".into(), next: None, buttons: vec![] }),
        ]);
        assert!(validate_flow(&f).unwrap_err().iter().any(|e| e.contains("重复")));
    }

    #[test]
    fn next_to_unknown_step_is_rejected() {
        let f = flow(vec![FlowStep::Show(ShowStep { id: "a".into(), next: Some("nope".into()), buttons: vec![] })]);
        let err = validate_flow(&f).unwrap_err();
        assert!(err.iter().any(|e| e.contains("不存在")), "{err:?}");
    }

    #[test]
    fn next_to_self_is_rejected() {
        let f = flow(vec![FlowStep::Show(ShowStep { id: "a".into(), next: Some("a".into()), buttons: vec![] })]);
        assert!(validate_flow(&f).unwrap_err().iter().any(|e| e.contains("自己")));
    }

    #[test]
    fn empty_steps_and_empty_call_action_are_rejected() {
        assert!(validate_flow(&flow(vec![])).is_err());
        let f = flow(vec![FlowStep::Call(CallStep {
            id: "c".into(),
            action: "  ".into(),
            next: None,
        })]);
        assert!(validate_flow(&f).unwrap_err().iter().any(|e| e.contains("action")));
    }
}
