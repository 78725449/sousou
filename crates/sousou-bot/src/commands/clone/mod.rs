//! `/clone` 克隆机器人（§9 迁移表 + 深链落点）。
//!
//! 旧模型里 CloneBot 深链落到页面 `clone.bot`（MenuDoc 页面）；新模型是一条命令：
//! `Call(bot.clone.help)` → Done（`bot.clone.help` 返回操作引导文本）。

use std::collections::BTreeMap;

use sousou_core::flow::{
    CallStep, CommandCopy, CommandSpec, DoneStep, EntryScope, FlowDef, FlowStep, StepCopy,
};

pub const CLONE_HELP_ACTION: &str = "bot.clone.help";

pub fn command() -> CommandSpec {
    CommandSpec {
        name: "clone".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "克隆机器人".into(),
        flow: "bot.clone.help".into(),
    }
}

pub fn flow() -> FlowDef {
    FlowDef {
        id: "bot.clone.help".into(),
        steps: vec![
            FlowStep::Call(CallStep {
                id: "help".into(),
                action: CLONE_HELP_ACTION.into(),
                next: Some("done".into()),
            }),
            FlowStep::Done(DoneStep { id: "done".into() }),
        ],
    }
}

pub fn copy() -> CommandCopy {
    let mut steps = BTreeMap::new();
    steps.insert(
        "help".to_string(),
        StepCopy {
            title: "克隆机器人".into(),
            prompt: "🤖 克隆机器人：请按 @BotFather 的指引创建机器人，然后把 BotFather 发来的消息转发到这里。".into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    steps.insert(
        "done".to_string(),
        StepCopy { title: "完成".into(), prompt: String::new(), placeholder: String::new(), hint: String::new() },
    );
    CommandCopy {
        description: "克隆机器人".into(),
        entry_hint: "创建你自己的克隆机器人".into(),
        steps,
        buttons: BTreeMap::new(),
    }
}
