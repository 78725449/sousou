//! 流程引擎（docs/command-subject-contract.md §1 ③、§8）。
//!
//! **通用引擎，不含任何具体命令**：跑 `FlowDef`、管 `session`、产 `FlowOutcome`。
//! 类型（`FlowDef` / `FlowStep` / `CommandSpec` / `CommandCopy` / `FlowOutcome`）在
//! `sousou_core::flow`（代码真源），这里只做引擎与再导出。
//!
//! 依赖方向：`entry → commands → flows → ports`；本模块**不知道 render 存在**，
//! 也不碰 Telegram。

pub mod engine;

pub use engine::{explicit_next, step_outcome, FlowEngine};
pub use sousou_core::flow::{
    AskStep, ButtonBinding, CallStep, ChooseStep, CommandCopy, CommandSpec, DoneStep, EntryKind,
    FlowDef, FlowEffect, FlowOutcome, FlowScope, FlowStep, OverrideField, OverrideTarget, OwnerKind,
    SessionStatus, ShowStep, StartStep, StepCopy,
};
pub use sousou_core::flow::store::{CommandFlowStore, FlowSession};
