//! 广告下单（`ads.order`）—— 7 步状态机（docs/command-subject-contract.md §11 步骤 5 样板）。
//!
//! 一条命令 = 一个目录：声明（`command`）+ 流程骨架（`flow`）+ 默认文案（`copy`）。
//! 流程（与旧 `features/ads/orders.rs` 的 state 机一一对应）：
//!
//! ```text
//! title → url → keyword → match_mode → target_chat → content → confirm → submit
//!                          │(空=全站) └(Choose)        │(external 才走)   │(Call)
//!                          └──────── skip ─────────────┘                  └→ done
//! ```
//!
//! 这是一条**命令**（`published: false`，按钮进；见 §9 迁移表最后一行），
//! 但流程骨架是代码真源。**分支（keyword 选填 → 跳过 match_mode；
//! external 才走 target_chat / content）靠 `Choose` 的 `next`**；
//! 真正的「是否 external」判定在端口里（`ads.order.create`），骨架先给全 7 步。

use std::collections::BTreeMap;

use sousou_core::flow::{
    AskStep, CallStep, ChooseStep, CommandCopy, CommandSpec, DoneStep, EntryScope, FlowDef,
    FlowOption, FlowStep, ShowStep, StepCopy,
};

/// 端口动作 id（与旧 `features/ads/orders.rs` 的 `ORDER_CREATE_ID` 同一个）。
pub const AD_ORDER_CREATE_ACTION: &str = "ads.order.create";

/// 命令声明（§7 第 1 步）。
pub fn command() -> CommandSpec {
    CommandSpec {
        name: "adsorder".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "广告下单".into(),
        flow: "ads.order".into(),
    }
}

/// 流程骨架（§7 第 2 步）：7 个输入步 + 1 个 call + 1 个 done。
///
/// `keyword` 是 `Choose`：`-`（全站）直接跳到 `target_chat`；填了关键词走 `match_mode`。
/// `match_mode` 是 `Choose`：模糊 / 精确，都走 `target_chat`。
pub fn flow() -> FlowDef {
    FlowDef {
        id: "ads.order".into(),
        steps: vec![
            // 广告位 id（`ads.order.create` 的必填输入）。旧模型由变量模板按钮带进来；
            // 新模型没有变量模板了 → 放在流程第一步（§7 DoD：不改编排 /xxx 也能跑对）。
            FlowStep::Ask(AskStep { id: "slot_id".into(), next: Some("title".into()) }),
            FlowStep::Ask(AskStep { id: "title".into(), next: Some("url".into()) }),
            FlowStep::Ask(AskStep { id: "url".into(), next: Some("keyword".into()) }),
            FlowStep::Choose(ChooseStep {
                id: "keyword".into(),
                options: vec![
                    FlowOption {
                        id: "sitewide".into(),
                        label: "全站投放（不填关键词）".into(),
                        next: Some("target_chat".into()),
                    },
                    FlowOption {
                        id: "keyword".into(),
                        label: "填写关键词".into(),
                        next: Some("match_mode".into()),
                    },
                ],
                next: Some("target_chat".into()),
            }),
            FlowStep::Choose(ChooseStep {
                id: "match_mode".into(),
                options: vec![
                    FlowOption {
                        id: "broad".into(),
                        label: "模糊匹配".into(),
                        next: Some("target_chat".into()),
                    },
                    FlowOption {
                        id: "exact".into(),
                        label: "精确匹配".into(),
                        next: Some("target_chat".into()),
                    },
                ],
                next: Some("target_chat".into()),
            }),
            FlowStep::Ask(AskStep { id: "target_chat".into(), next: Some("content".into()) }),
            FlowStep::Ask(AskStep { id: "content".into(), next: Some("confirm".into()) }),
            FlowStep::Show(ShowStep { id: "confirm".into(), next: Some("submit".into()), buttons: vec![] }),
            FlowStep::Call(CallStep {
                id: "submit".into(),
                action: AD_ORDER_CREATE_ACTION.into(),
                next: Some("done".into()),
            }),
            FlowStep::Done(DoneStep { id: "done".into() }),
        ],
    }
}

/// 默认文案（§7 第 2 步顺带写）：沿用旧 `ad_step_question` 的文案。
pub fn copy() -> CommandCopy {
    let mut steps = BTreeMap::new();
    let mut add = |id: &str, title: &str, prompt: &str| {
        steps.insert(
            id.to_string(),
            StepCopy {
                title: title.into(),
                prompt: prompt.into(),
                placeholder: String::new(),
                hint: String::new(),
            },
        );
    };
    add("slot_id", "广告下单 · 广告位", "🆔 <b>广告下单 · 广告位</b>

请输入广告位 ID（数字）：");
    add("title", "广告下单 · 标题", "📝 <b>广告下单 · 标题</b>\n\n请输入广告标题（1–80 字）：");
    add("url", "广告下单 · 链接", "🔗 <b>广告下单 · 链接</b>\n\n请输入跳转链接（以 http:// 或 https:// 开头，不超过 500 字）：");
    add("keyword", "广告下单 · 关键词", "🔑 <b>广告下单 · 关键词</b>\n\n请输入触发关键词/品牌词；选「全站投放」则不填：");
    add("match_mode", "广告下单 · 匹配方式", "🎯 <b>广告下单 · 匹配方式</b>\n\n请选择匹配方式：");
    add("target_chat", "广告下单 · 投放目标", "📌 <b>广告下单 · 投放目标</b>\n\n请输入目标群/频道的数字 ID 或 @用户名：");
    add("content", "广告下单 · 文案（可选）", "✍️ <b>广告下单 · 文案（可选）</b>\n\n请输入广告文案；发送 <code>-</code> 跳过：");
    add("confirm", "请确认广告订单", "🧾 <b>请确认广告订单</b>");
    add("submit", "提交订单", "正在提交广告订单…");
    add("done", "已提交", "✅ 广告订单已提交，请按提示完成支付。");

    // 选择项的按钮 label（`button.<id>.label` 的默认值，可被编排覆盖）。
    let mut buttons = BTreeMap::new();
    buttons.insert("keyword.sitewide".to_string(), "全站投放".to_string());
    buttons.insert("keyword.keyword".to_string(), "填写关键词".to_string());
    buttons.insert("match_mode.broad".to_string(), "模糊匹配".to_string());
    buttons.insert("match_mode.exact".to_string(), "精确匹配".to_string());

    CommandCopy {
        description: "广告下单".into(),
        entry_hint: "选择广告位后按步骤填写广告信息".into(),
        steps,
        buttons,
    }
}
