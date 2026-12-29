//! `/report` 命令（docs/command-subject-contract.md §11 步骤 4）：**多步** `Ask` + `Call`。
//!
//! 一条命令 = 一个目录：声明（`command`）+ 流程骨架（`flow`）+ 默认文案（`copy`）。
//! 流程：`ask_target`（等用户输入举报对象）→ `create`（调 `report.create` 端口）→ `done`。
//! 用户想取消 → `/cancel`（不是这条 flow 的一部分；跑的是独立命令）。

use std::collections::BTreeMap;

use sousou_core::flow::{
    AskStep, CallStep, CommandCopy, CommandSpec, DoneStep, FlowDef, EntryScope, FlowStep, StepCopy,
};

pub const REPORT_CREATE_ACTION: &str = "report.create";

/// 命令声明（§7 第 1 步）。
pub fn command() -> CommandSpec {
    CommandSpec {
        name: "report".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "举报".into(),
        flow: "report.create".into(),
    }
}

/// 流程骨架（§7 第 2 步）：Ask → Call → Done（三步）。
pub fn flow() -> FlowDef {
    FlowDef {
        id: "report.create".into(),
        steps: vec![
            FlowStep::Ask(AskStep { id: "ask_target".into(), next: Some("create".into()) }),
            FlowStep::Call(CallStep {
                id: "create".into(),
                action: REPORT_CREATE_ACTION.into(),
                next: Some("done".into()),
            }),
            FlowStep::Done(DoneStep { id: "done".into() }),
        ],
    }
}

/// 默认文案（§7 第 2 步顺带写）。
pub fn copy() -> CommandCopy {
    let mut steps = BTreeMap::new();
    steps.insert(
        "ask_target".to_string(),
        StepCopy {
            title: "举报".into(),
            prompt: "🚨 请直接发送举报内容：<code>@违规频道名 举报原因</code>；发送 /cancel 取消。".into(),
            placeholder: "@违规频道名 举报原因".into(),
            hint: String::new(),
        },
    );
    steps.insert(
        "create".to_string(),
        StepCopy {
            title: "提交举报".into(),
            prompt: "正在提交举报…".into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    steps.insert(
        "done".to_string(),
        StepCopy {
            title: "已提交".into(),
            prompt: "✅ 感谢反馈，举报已进入风控审核队列。".into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    CommandCopy {
        description: "举报".into(),
        entry_hint: "发送 /report 举报违规内容".into(),
        steps,
        buttons: BTreeMap::new(),
    }
}
