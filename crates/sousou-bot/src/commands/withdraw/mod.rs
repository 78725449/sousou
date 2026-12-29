//! `/withdraw` 提现（按钮触发，`published: false` 的按钮命令）—— §9 迁移表：
//! 「广告下单 / 充值 / 提现（按钮进）= 命令 + 流程（`published: false`，只由按钮触发）」。
//!
//! 旧模型里 `wallet.withdraw.request` 用 `ActionPrompt` 自己收「金额 地址」，
//! 新模型把输入步搬到 flow：`Ask(amount) → Ask(address) → Call → Done`
//! （§13：会话只走 Session，不许动作自存状态）。

use std::collections::BTreeMap;

use sousou_core::flow::{
    AskStep, CallStep, CommandCopy, CommandSpec, DoneStep, EntryScope, FlowDef, FlowStep, StepCopy,
};

pub const WITHDRAW_ACTION: &str = "wallet.withdraw.request";

pub fn command() -> CommandSpec {
    CommandSpec {
        name: "withdraw".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "申请提现".into(),
        flow: "bot.withdraw.request".into(),
    }
}

/// `Ask(amount)` → `Ask(address)` → `Call(wallet.withdraw.request)` → `Done`。
pub fn flow() -> FlowDef {
    FlowDef {
        id: "bot.withdraw.request".into(),
        steps: vec![
            FlowStep::Ask(AskStep { id: "amount".into(), next: Some("address".into()) }),
            FlowStep::Ask(AskStep { id: "address".into(), next: Some("request".into()) }),
            FlowStep::Call(CallStep {
                id: "request".into(),
                action: WITHDRAW_ACTION.into(),
                next: Some("done".into()),
            }),
            FlowStep::Done(DoneStep { id: "done".into() }),
        ],
    }
}

pub fn copy() -> CommandCopy {
    let mut steps = BTreeMap::new();
    steps.insert(
        "amount".to_string(),
        StepCopy {
            title: "申请提现 · 金额".into(),
            prompt: "💸 请输入提现金额（例如 <code>10</code>）；发送 /cancel 取消。".into(),
            placeholder: "10".into(),
            hint: String::new(),
        },
    );
    steps.insert(
        "address".to_string(),
        StepCopy {
            title: "申请提现 · 收款地址".into(),
            prompt: "🏦 请输入收款地址（USDT-TRC20 的 <code>T...</code> 或 TON 地址）；发送 /cancel 取消。".into(),
            placeholder: "T...".into(),
            hint: String::new(),
        },
    );
    steps.insert(
        "request".to_string(),
        StepCopy {
            title: "提交提现".into(),
            prompt: "正在提交提现申请…".into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    steps.insert(
        "done".to_string(),
        StepCopy {
            title: "完成".into(),
            prompt: "✅ 提现申请已提交。".into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    CommandCopy {
        description: "申请提现".into(),
        entry_hint: "申请提现（金额 + 收款地址）".into(),
        steps,
        buttons: BTreeMap::new(),
    }
}
