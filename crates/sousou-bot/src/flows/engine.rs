//! 流程引擎：跑 `FlowDef`、按步骤产 `FlowOutcome`（不含任何具体命令）。
//!
//! 地基阶段只做「步骤 → 中性结果」的纯映射；会话读写走 `sousou_core::flow::store`。

use std::collections::BTreeMap;

use sousou_core::flow::{CommandCopy, CommandSpec, FlowDef, FlowOutcome, FlowStep};

/// 一次流程运行所需的注册表快照（命令 / 流程 / 默认话术）。
///
/// 全部来自**代码**（`commands/flow_registry.rs`），不从 DB 读。
#[derive(Debug, Default, Clone)]
pub struct FlowEngine {
    /// `(scope, name) -> CommandSpec`（同一 name 可在不同 scope 各有一条：`config` 群/频道）。
    commands: BTreeMap<(String, String), CommandSpec>,
    flows: BTreeMap<String, FlowDef>,
    copies: BTreeMap<String, CommandCopy>,
}

/// `EntryScope` 的稳定文本键（DB / map key 用）。
fn scope_key(scope: sousou_core::flow::EntryScope) -> String {
    match scope {
        sousou_core::flow::EntryScope::Bot => "bot".into(),
        sousou_core::flow::EntryScope::Group => "group".into(),
        sousou_core::flow::EntryScope::Channel => "channel".into(),
    }
}

impl FlowEngine {
    /// 从代码注册表构建。`commands` 里的 `flow` 必须能在 `flows` 里查到；
    /// 悬空 → 返回错误（§6 约束 1 的运行时侧）。
    pub fn new(
        commands: Vec<CommandSpec>,
        flows: Vec<FlowDef>,
        copies: BTreeMap<String, CommandCopy>,
    ) -> Result<Self, String> {
        let mut flow_map: BTreeMap<String, FlowDef> = BTreeMap::new();
        for f in flows {
            // 启动期自检（§6）：step id 唯一、next 指向存在、Call 有 action。
            if let Err(errors) = sousou_core::flow::validate_flow(&f) {
                return Err(format!("flow `{}` 结构非法：{}", f.id, errors.join("；")));
            }
            flow_map.insert(f.id.clone(), f);
        }
        let mut cmd_map: BTreeMap<(String, String), CommandSpec> = BTreeMap::new();
        for c in commands {
            if !flow_map.contains_key(&c.flow) {
                return Err(format!("command `{}` 指向不存在的 flow `{}`", c.name, c.flow));
            }
            let key = (scope_key(c.scope), c.name.clone());
            if cmd_map.contains_key(&key) {
                return Err(format!(
                    "重复命令 `{}`（scope {} 各一条）",
                    c.name,
                    scope_key(c.scope)
                ));
            }
            cmd_map.insert(key, c);
        }
        Ok(Self { commands: cmd_map, flows: flow_map, copies })
    }

    /// 按名字查（`scope` 不限 —— 只在不重名时用；要按 scope 查用 `command_in_scope`）。
    pub fn command(&self, name: &str) -> Option<&CommandSpec> {
        self.commands
            .iter()
            .find(|((_scope, n), _)| n == name)
            .map(|(_, c)| c)
    }

    /// 按 `(scope, name)` 精确查（同名不同 scope 的正解：`config` 群 vs 频道）。
    pub fn command_in_scope(&self, scope: sousou_core::flow::EntryScope, name: &str) -> Option<&CommandSpec> {
        self.commands.get(&(scope_key(scope), name.to_string()))
    }

    /// 按 `(scope, name-or-alias)` 查（§1：「别名只参与路由」）。
    ///
    /// 先按 name 精确命中；未命中再扫描该 scope 下每条命令的 `aliases`。
    pub fn resolve_in_scope(
        &self,
        scope: sousou_core::flow::EntryScope,
        name: &str,
    ) -> Option<&CommandSpec> {
        if let Some(c) = self.command_in_scope(scope, name) {
            return Some(c);
        }
        let key = scope_key(scope);
        self.commands
            .iter()
            .filter(|((s, _), _)| *s == key)
            .map(|(_, c)| c)
            .find(|c| c.aliases.iter().any(|a| a == name))
    }

    /// 某个 scope 的全部命令（编排页左列按 scope 过滤用，§10）。
    pub fn commands_in_scope(
        &self,
        scope: sousou_core::flow::EntryScope,
    ) -> impl Iterator<Item = &CommandSpec> {
        let key = scope_key(scope);
        self.commands
            .iter()
            .filter(move |((s, _), _)| *s == key)
            .map(|(_, c)| c)
    }

    pub fn commands(&self) -> impl Iterator<Item = &CommandSpec> {
        self.commands.values()
    }

    pub fn flow_for_command(&self, name: &str) -> Option<&FlowDef> {
        let spec = self.command(name)?;
        self.flows.get(&spec.flow)
    }

    pub fn flow_for_command_in_scope(
        &self,
        scope: sousou_core::flow::EntryScope,
        name: &str,
    ) -> Option<&FlowDef> {
        let spec = self.command_in_scope(scope, name)?;
        self.flows.get(&spec.flow)
    }

    pub fn flow(&self, id: &str) -> Option<&FlowDef> {
        self.flows.get(id)
    }

    /// 某条命令的默认话术。key 是 `scope:name`（同 name 不同 scope 不冲突）。
    pub fn copy_for(&self, name: &str) -> Option<&CommandCopy> {
        let spec = self.command(name)?;
        self.copy_for_in_scope(spec.scope, name)
    }

    pub fn copy_for_in_scope(
        &self,
        scope: sousou_core::flow::EntryScope,
        name: &str,
    ) -> Option<&CommandCopy> {
        self.copies.get(&format!("{}:{}", scope_key(scope), name))
    }

    /// 该命令第一步产出的中性结果。命令不存在 → `None`。
    pub fn first_outcome(&self, command: &str) -> Option<FlowOutcome> {
        let flow = self.flow_for_command(command)?;
        let first = flow.steps.first()?;
        Some(step_outcome(first))
    }

    /// 按 step id 取该步的中性结果。
    pub fn outcome_of_step(&self, command: &str, step_id: &str) -> Option<FlowOutcome> {
        let flow = self.flow_for_command(command)?;
        let step = flow.steps.iter().find(|s| s.id() == step_id)?;
        Some(step_outcome(step))
    }

    /// 某步骤的默认「下一步」id（`next` 字段；空 = 顺序落到下一步）。
    pub fn next_step_id(&self, command: &str, step_id: &str) -> Option<String> {
        let flow = self.flow_for_command(command)?;
        let idx = flow.steps.iter().position(|s| s.id() == step_id)?;
        match flow.steps.get(idx) {
            Some(step) => match explicit_next(step) {
                Some(n) => Some(n.to_string()),
                None => flow.steps.get(idx + 1).map(|s| s.id().to_string()),
            },
            None => None,
        }
    }
}

/// 步骤 → 中性结果（§6「`ActionOutcome` 是中性结果」的流程侧对应）。
pub fn step_outcome(step: &FlowStep) -> FlowOutcome {
    match step {
        FlowStep::Ask(s) => FlowOutcome::Ask { step_id: s.id.clone() },
        FlowStep::Choose(s) => FlowOutcome::Choose { step_id: s.id.clone() },
        FlowStep::Show(s) => FlowOutcome::Show { step_id: s.id.clone() },
        FlowStep::Call(s) => FlowOutcome::Call { action: s.action.clone() },
        FlowStep::Done(_) => FlowOutcome::Done,
    }
}

/// 显式 `next`（没有就返回 `None`，由调用方按顺序取下一步）。
pub fn explicit_next(step: &FlowStep) -> Option<&str> {
    match step {
        FlowStep::Ask(s) => s.next.as_deref(),
        FlowStep::Choose(s) => s.next.as_deref(),
        FlowStep::Show(s) => s.next.as_deref(),
        FlowStep::Call(s) => s.next.as_deref(),
        FlowStep::Done(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::flow::{EntryScope, ShowStep};

    fn help_flow() -> FlowDef {
        FlowDef {
            id: "help.show".into(),
            steps: vec![FlowStep::Show(ShowStep { id: "help".into(), next: None, buttons: vec![] })],
        }
    }

    fn help_command() -> CommandSpec {
        CommandSpec {
            name: "help".into(),
            aliases: vec![],
            scope: EntryScope::Bot,
            admin_only: false,
            description: "帮助".into(),
            flow: "help.show".into(),
        }
    }

    #[test]
    fn empty_registry_starts_and_resolves_nothing() {
        let engine = FlowEngine::new(vec![], vec![], BTreeMap::new()).expect("空注册表也能构建");
        assert_eq!(engine.first_outcome("help"), None);
        assert_eq!(engine.commands().count(), 0);
    }

    #[test]
    fn command_resolves_to_its_first_outcome() {
        let engine = FlowEngine::new(
            vec![help_command()],
            vec![help_flow()],
            BTreeMap::new(),
        )
        .expect("合法注册");
        assert_eq!(
            engine.first_outcome("help"),
            Some(FlowOutcome::Show { step_id: "help".into() })
        );
        assert_eq!(engine.copy_for("help"), None);
    }

    #[test]
    fn command_pointing_at_missing_flow_is_rejected() {
        let mut cmd = help_command();
        cmd.flow = "nope".into();
        let err = FlowEngine::new(vec![cmd], vec![help_flow()], BTreeMap::new()).unwrap_err();
        assert!(err.contains("nope"), "{err}");
    }

    #[test]
    fn sequential_next_falls_through_to_the_following_step() {
        let flow = FlowDef {
            id: "multi".into(),
            steps: vec![
                FlowStep::Ask(sousou_core::flow::AskStep { id: "a".into(), next: None }),
                FlowStep::Show(ShowStep { id: "b".into(), next: None, buttons: vec![] }),
            ],
        };
        let cmd = CommandSpec {
            name: "multi".into(),
            aliases: vec![],
            scope: EntryScope::Bot,
            admin_only: false,
            description: "多步".into(),
            flow: "multi".into(),
        };
        let engine = FlowEngine::new(vec![cmd], vec![flow], BTreeMap::new()).unwrap();
        assert_eq!(engine.next_step_id("multi", "a").as_deref(), Some("b"));
        assert_eq!(engine.next_step_id("multi", "b"), None);
    }
}
