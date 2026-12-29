//! 入口层（docs/command-subject-contract.md §1 ①、§5.1）：收更新 → 解析成中性事件。
//!
//! 地基阶段只定义**启动编排**的中性执行计划：`start_flow` 有序列表
//! （welcome / command / home）→ 一串待执行步骤。真正的 Telegram 更新解析与
//! 令牌生成在后续步骤接入（这里不碰 teloxide）。

use sousou_core::flow::StartStep;

/// 启动编排的执行计划：一条 `start_flow` 展开成有序步骤。
///
/// 规则（§5.1）：`welcome` 最多一条且必须在最前；`home` 最多一次。
/// 违反 → 拒绝（返回 Err），不是运行期悄悄纠正。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPlan {
    pub steps: Vec<StartStep>,
}

impl StartPlan {
    /// 校验并展开。空列表 = 什么都不做（允许，等价「没有启动编排」）。
    pub fn from_steps(steps: Vec<StartStep>) -> Result<Self, String> {
        let mut welcome_seen = false;
        let mut home_seen = false;
        for (i, step) in steps.iter().enumerate() {
            match step {
                StartStep::Welcome => {
                    if welcome_seen {
                        return Err("start_flow: welcome 只能有一条".into());
                    }
                    if i != 0 {
                        return Err("start_flow: welcome 必须在最前".into());
                    }
                    welcome_seen = true;
                }
                StartStep::Home => {
                    if home_seen {
                        return Err("start_flow: home 最多一次".into());
                    }
                    home_seen = true;
                }
                StartStep::Command { command } => {
                    if command.trim().is_empty() {
                        return Err("start_flow: command 不能为空".into());
                    }
                }
            }
        }
        Ok(Self { steps })
    }

    /// 裸 `/start` 触发的执行计划：`[home]` 是默认（没有编排时）。
    pub fn default_home() -> Self {
        Self { steps: vec![StartStep::Home] }
    }

    /// 计划里要依次跑的命令（按顺序，供后续执行器消费）。
    pub fn commands(&self) -> Vec<&str> {
        self.steps
            .iter()
            .filter_map(|s| match s {
                StartStep::Command { command } => Some(command.as_str()),
                _ => None,
            })
            .collect()
    }

    /// 是否需要欢迎消息。
    pub fn has_welcome(&self) -> bool {
        self.steps.iter().any(|s| matches!(s, StartStep::Welcome))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_start_flow_is_allowed() {
        let plan = StartPlan::from_steps(vec![]).unwrap();
        assert!(plan.commands().is_empty());
        assert!(!plan.has_welcome());
    }

    #[test]
    fn welcome_must_be_first_and_unique() {
        let ok = StartPlan::from_steps(vec![
            StartStep::Welcome,
            StartStep::Command { command: "rank".into() },
        ]);
        assert!(ok.is_ok(), "{ok:?}");

        let err = StartPlan::from_steps(vec![
            StartStep::Command { command: "rank".into() },
            StartStep::Welcome,
        ])
        .unwrap_err();
        assert!(err.contains("最前"), "{err}");

        let err = StartPlan::from_steps(vec![StartStep::Welcome, StartStep::Welcome]).unwrap_err();
        assert!(err.contains("只能有一条"), "{err}");
    }

    #[test]
    fn home_at_most_once() {
        let err = StartPlan::from_steps(vec![StartStep::Home, StartStep::Home]).unwrap_err();
        assert!(err.contains("home"), "{err}");
        assert_eq!(StartPlan::default_home().steps, vec![StartStep::Home]);
    }

    #[test]
    fn commands_are_kept_in_order() {
        let plan = StartPlan::from_steps(vec![
            StartStep::Welcome,
            StartStep::Command { command: "rank".into() },
            StartStep::Command { command: "hot".into() },
        ])
        .unwrap();
        assert_eq!(plan.commands(), vec!["rank", "hot"]);
    }
}
