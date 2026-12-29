//! 启动编排执行（docs/command-subject-contract.md §5.1、§13.2.1）。
//!
//! `/start` 触发后按 `start_flow[menu_id]` 的**有序列表**执行：
//! `welcome` / `command(N)` / `home`。这里只做**纯规划**（把列表展开成动作序列），
//! 不碰 Telegram；真正发消息（render）与跑命令（flows）由调用方按序列执行。
//!
//! 规则（§5.1）：
//! 1. `welcome` 最多一条且必须在最前；`command` / `home` 按列表顺序执行。
//! 2. 欢迎的键盘按钮 = `nav_button(owner_kind = start_welcome)`，绑定仍 `Command` / `Url`。
//! 3. `command(N)` 跑的是那条命令的**同一条 flow、同一套渲染**（不自带实现）。
//! 4. **深链参数优先**：带 payload 的 `/start` 不吃 `start_flow`。
//! 5. 发布时校验：`command` 存在且 `scope = bot`、`admin_only = false`。
//! 6. 启动序列 = **一条 session（run）**，整段钉同一个 `menu_id + revision_id`。
//! 7. 命令菜单（`setMyCommands`）不进 `start_flow`。

use sousou_core::flow::{CommandFlowStore, CommandSpec, StartStep};

use super::StartPlan;

/// 启动序列中的一个可执行动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartAction {
    /// 发欢迎消息（文案 + 键盘按钮，按钮行按 `start_welcome` 查）。
    Welcome,
    /// 跑一条命令（同名命令必须已注册）。
    Command(String),
    /// 打开主页（`nav_button(owner_kind = home)` 的单层按钮列表）。
    Home,
}

impl StartAction {
    /// 文件名/调试用文本。
    pub fn label(&self) -> String {
        match self {
            StartAction::Welcome => "welcome".into(),
            StartAction::Command(name) => format!("command({name})"),
            StartAction::Home => "home".into(),
        }
    }
}

/// 把 `start_flow` 列表展开成动作序列（保持顺序）。
pub fn expand(plan: &StartPlan) -> Vec<StartAction> {
    plan.steps
        .iter()
        .map(|s| match s {
            StartStep::Welcome => StartAction::Welcome,
            StartStep::Command { command } => StartAction::Command(command.clone()),
            StartStep::Home => StartAction::Home,
        })
        .collect()
}

/// 校验 `start_flow` 的 `command(N)` 是否合法（§5.1 规则 5 / 守卫 11）。
///
/// 合法 = 命令存在、`scope == Bot`、`admin_only == false`。
/// 返回 `Err(原因列表)`；空 = 全部合法。发布时用它拒绝发布。
pub fn validate_start_flow(plan: &StartPlan, commands: &[CommandSpec]) -> Result<(), Vec<String>> {
    // 唯一实现：引用规则在 `sousou_core::flow::start`（守卫 11 直接测它）。
    sousou_core::flow::validate_start_commands(&plan.steps, commands)
}

/// 裸 `/start` 是否走 `start_flow`（§5.1 规则 4、§6 约束 16）。
///
/// 带 payload 的深链（`t.me/bot?start=ref_123` 等）**不吃** `start_flow`，走各自逻辑。
pub fn bare_start_uses_start_flow(deep_link_payload: Option<&str>) -> bool {
    match deep_link_payload {
        None => true,
        Some(p) => p.trim().is_empty(),
    }
}

/// 启动序列里有没有对应的 `start_flow` 编排（`entry(kind = start_flow)` 的 payload）。
///
/// `None` → 默认 `[home]`（§5.1「默认（旧启动落点=主页）」）。
pub fn plan_or_default(start_steps: Option<Vec<StartStep>>) -> Result<StartPlan, String> {
    match start_steps {
        Some(steps) => StartPlan::from_steps(steps),
        None => Ok(StartPlan::default_home()),
    }
}

/// 从存储读某个菜单的 `start_flow` 编排（`entry(kind = start_flow)`）。
pub async fn load_start_flow(
    store: &dyn CommandFlowStore,
    menu_id: i64,
) -> sousou_core::Result<Option<Vec<StartStep>>> {
    let entries = store.list_entries(menu_id).await?;
    let row = entries
        .iter()
        .find(|e| sousou_core::flow::EntryKind::parse(&e.kind) == Some(sousou_core::flow::EntryKind::StartFlow));
    let Some(row) = row else { return Ok(None) };
    let steps: Vec<StartStep> = serde_json::from_str(&row.ref_id)
        .map_err(|e| sousou_core::SousouError::Storage(format!("start_flow payload 无效：{e}")))?;
    Ok(Some(steps))
}

/// 把 `start_flow` 写到存储（`entry(kind = start_flow)`，`ref` 存 JSON 列表）。
pub async fn save_start_flow(
    store: &dyn CommandFlowStore,
    menu_id: i64,
    steps: &[StartStep],
) -> sousou_core::Result<()> {
    let payload = serde_json::to_string(steps)
        .map_err(|e| sousou_core::SousouError::Storage(format!("start_flow 序列化失败：{e}")))?;
    let row = sousou_core::flow::FlowEntry {
        menu_id,
        kind: sousou_core::flow::EntryKind::StartFlow.as_str().into(),
        ref_id: payload,
        published: true,
        sort: 0,
    };
    store.upsert_entry(&row).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::flow::{CommandSpec, EntryScope};

    fn bot_cmd(name: &str) -> CommandSpec {
        CommandSpec {
            name: name.into(),
            aliases: vec![],
            scope: EntryScope::Bot,
            admin_only: false,
            description: "x".into(),
            flow: format!("{name}.flow"),
        }
    }

    #[test]
    fn expand_keeps_order_and_kinds() {
        let plan = StartPlan::from_steps(vec![
            StartStep::Welcome,
            StartStep::Command { command: "rank".into() },
            StartStep::Home,
        ])
        .unwrap();
        assert_eq!(
            expand(&plan),
            vec![
                StartAction::Welcome,
                StartAction::Command("rank".into()),
                StartAction::Home
            ]
        );
    }

    #[test]
    fn validate_accepts_bot_non_admin_command() {
        let plan = StartPlan::from_steps(vec![StartStep::Command { command: "rank".into() }]).unwrap();
        assert!(validate_start_flow(&plan, &[bot_cmd("rank")]).is_ok());
    }

    #[test]
    fn validate_rejects_missing_group_and_admin_only() {
        let plan = StartPlan::from_steps(vec![StartStep::Command { command: "nope".into() }]).unwrap();
        let errs = validate_start_flow(&plan, &[]).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("不存在")), "{errs:?}");

        let mut group = bot_cmd("warn");
        group.scope = EntryScope::Group;
        let plan = StartPlan::from_steps(vec![StartStep::Command { command: "warn".into() }]).unwrap();
        let errs = validate_start_flow(&plan, &[group]).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("scope")), "{errs:?}");

        let mut admin = bot_cmd("cfg");
        admin.admin_only = true;
        let plan = StartPlan::from_steps(vec![StartStep::Command { command: "cfg".into() }]).unwrap();
        let errs = validate_start_flow(&plan, &[admin]).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("admin_only")), "{errs:?}");
    }

    #[test]
    fn deep_link_payload_beats_start_flow() {
        assert!(bare_start_uses_start_flow(None));
        assert!(bare_start_uses_start_flow(Some("")));
        assert!(!bare_start_uses_start_flow(Some("ref_123")));
    }

    #[test]
    fn missing_start_flow_defaults_to_home() {
        let plan = plan_or_default(None).unwrap();
        assert_eq!(plan.steps, vec![StartStep::Home]);
    }
}
