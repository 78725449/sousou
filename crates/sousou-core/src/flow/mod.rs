//! 「命令是主体」的流程契约（docs/command-subject-contract.md §1–§3、§13）。
//!
//! 这里是**代码真源**的类型面：命令声明、流程骨架、话术默认值。
//! 编排（DB 里的 `copy_override` / `nav_button` / `entry` / `revision` / `session`）
//! 只改这个面之上的「差异」，不改骨架。
//!
//! 依赖方向：`entry → commands → flows → ports`；本模块是纯数据（无 IO、无 Telegram）。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;


pub mod start;
pub mod store;
pub mod validate;

pub use store::{
    CommandFlowStore, CopyOverride, FlowEntry, FlowRevision, FlowSession, NavButton,
};
pub use start::{bare_start_uses_start_flow, validate_start_commands, validate_start_steps};
pub use validate::{is_terminal, validate_flow};

/// 唯一实现来自 `crate::action` / `crate::action::EntryScope`（不在这里再造一份）。
pub use crate::action::{ActionEffect, EntryScope};


/// 命令声明（§1「命令」）。
///
/// **不声明入口**：`published` / `order` / 菜单按钮 / 深链 / 启动落点都归编排
/// （`entry` 表）。这里只回答「我是谁、谁能用、我的流程是哪条」。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSpec {
    /// 斜杠命令名，不含 `/`（小写 ASCII + 数字 + `_`）。
    pub name: String,
    /// 别名（只参与路由，不进菜单/命令投影）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub scope: EntryScope,
    /// 仅群/频道管理员可用。
    #[serde(default)]
    pub admin_only: bool,
    /// 默认描述（`command.description` 的默认值，可被编排覆盖）。
    pub description: String,
    /// 指向的流程 id；必须能在流程注册表里查到（编译期/启动期校验，§6 约束 1）。
    pub flow: String,
}

/// 流程骨架（§1「流程」）。**代码声明**，编排动不了。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowDef {
    pub id: String,
    pub steps: Vec<FlowStep>,
}

/// 流程步骤：只有 5 种（§1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FlowStep {
    /// 问用户要一个输入（文本 / 数字 / 选择）。
    Ask(AskStep),
    /// 让用户在若干选项里选一个。
    Choose(ChooseStep),
    /// 显示一屏内容（纯展示，等用户点按钮）。
    Show(ShowStep),
    /// 调一个端口动作（读/写/支付/外部）。
    Call(CallStep),
    /// 结束（可选地给一句收尾）。
    Done(DoneStep),
}

impl FlowStep {
    /// 该步骤的 id（`step.<id>.*` 的 `<id>`）。所有步骤都必须有稳定 id。
    pub fn id(&self) -> &str {
        match self {
            FlowStep::Ask(s) => &s.id,
            FlowStep::Choose(s) => &s.id,
            FlowStep::Show(s) => &s.id,
            FlowStep::Call(s) => &s.id,
            FlowStep::Done(s) => &s.id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskStep {
    pub id: String,
    /// 下一个步骤 id（回答后去哪）。空 = 顺序落到下一步。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChooseStep {
    pub id: String,
    pub options: Vec<FlowOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// 选择项：label 默认值在代码里，可被 `button.<id>.label` 覆盖。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowOption {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// `Show` 步：一屏内容 + 可选按钮（§2：按钮只指向命令或外链，没有 Page）。
///
/// 按钮是**骨架的一部分**（`rank` 的 4 个榜必须来自代码）；
/// 编排只能在 `nav_button(owner_kind = command_step)` 追加导航按钮，不能改这里的骨架。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowStep {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// 该步的按钮（单层）；`label` 默认在这里，可被 `button.<id>.label` 覆盖。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<ShowButton>,
}

/// `Show` 步的按钮：id（`button.<id>.label` 的 key）+ 默认 label + 绑定（§2）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowButton {
    pub id: String,
    pub label: String,
    pub binding: ButtonBinding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallStep {
    pub id: String,
    /// 调的动作 id（`ActionId` 字符串）。
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoneStep {
    pub id: String,
}

/// 话术默认值（§3）。**默认值永远在代码里**，编排只存与之不同的覆盖项。
///
/// key 固定：`command.description` / `command.entry_hint` / `step.<id>.*` /
/// `button.<id>.label`。字段不是「额外要填的表」——写流程那一步时顺带写。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandCopy {
    /// `command.description` 的默认值。
    pub description: String,
    /// `command.entry_hint` 的默认值（命令行 1–2 行提示）。
    #[serde(default)]
    pub entry_hint: String,
    /// `step.<id>.{title,prompt,placeholder,hint}` 的默认值。
    #[serde(default)]
    pub steps: BTreeMap<String, StepCopy>,
    /// `button.<id>.label` 的默认值。
    #[serde(default)]
    pub buttons: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepCopy {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default)]
    pub hint: String,
}

/// 中性结果（§6 编译期约束 4）：**不能**返回「我要发什么消息」这种形状。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FlowOutcome {
    /// 显示一屏（由 render 层渲染成 Telegram 消息/键盘）。
    Show { step_id: String },
    /// 问用户要输入（等下一次事件）。
    Ask { step_id: String },
    /// 让用户选（等下一次事件）。
    Choose { step_id: String },
    /// 继续调下一个动作。
    Call { action: String },
    /// 结束。
    Done,
    /// 局部刷新（结果区）。
    Refresh { inputs: BTreeMap<String, serde_json::Value> },
}

/// 编排建的按钮（§2）：只指向命令或外链，**没有 Page**。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ButtonBinding {
    Command { command: String },
    Url { url: String },
}

/// 编排存储层的枚举（§13.1）。DB 存 snake_case 字符串。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerKind {
    Home,
    StartWelcome,
    CommandStep,
}

impl OwnerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OwnerKind::Home => "home",
            OwnerKind::StartWelcome => "start_welcome",
            OwnerKind::CommandStep => "command_step",
        }
    }
    /// DB 文本 → 枚举；不认识返回 None（**不接受**未知字符串）。
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "home" => Some(OwnerKind::Home),
            "start_welcome" => Some(OwnerKind::StartWelcome),
            "command_step" => Some(OwnerKind::CommandStep),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    CommandMenu,
    ChatMenuButton,
    DeepLink,
    StartFlow,
}

impl EntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EntryKind::CommandMenu => "command_menu",
            EntryKind::ChatMenuButton => "chat_menu_button",
            EntryKind::DeepLink => "deep_link",
            EntryKind::StartFlow => "start_flow",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "command_menu" => Some(EntryKind::CommandMenu),
            "chat_menu_button" => Some(EntryKind::ChatMenuButton),
            "deep_link" => Some(EntryKind::DeepLink),
            "start_flow" => Some(EntryKind::StartFlow),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Active,
    Done,
    Cancelled,
    Expired,
}

impl SessionStatus {
    /// DB / 枚举用的 snake_case 文本。
    pub fn as_str(self) -> &'static str {
        match self {
            SessionStatus::Active => "active",
            SessionStatus::Done => "done",
            SessionStatus::Cancelled => "cancelled",
            SessionStatus::Expired => "expired",
        }
    }
}

/// `copy_override` 的 target_kind（§13.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverrideTarget {
    Command,
    Step,
    Button,
}

impl OverrideTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            OverrideTarget::Command => "command",
            OverrideTarget::Step => "step",
            OverrideTarget::Button => "button",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "command" => Some(OverrideTarget::Command),
            "step" => Some(OverrideTarget::Step),
            "button" => Some(OverrideTarget::Button),
            _ => None,
        }
    }
}

/// `copy_override.field`（§13.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverrideField {
    Description,
    EntryHint,
    Title,
    Prompt,
    Placeholder,
    Hint,
    Label,
}

impl OverrideField {
    pub fn as_str(self) -> &'static str {
        match self {
            OverrideField::Description => "description",
            OverrideField::EntryHint => "entry_hint",
            OverrideField::Title => "title",
            OverrideField::Prompt => "prompt",
            OverrideField::Placeholder => "placeholder",
            OverrideField::Hint => "hint",
            OverrideField::Label => "label",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "description" => Some(OverrideField::Description),
            "entry_hint" => Some(OverrideField::EntryHint),
            "title" => Some(OverrideField::Title),
            "prompt" => Some(OverrideField::Prompt),
            "placeholder" => Some(OverrideField::Placeholder),
            "hint" => Some(OverrideField::Hint),
            "label" => Some(OverrideField::Label),
            _ => None,
        }
    }
}

/// 启动编排的一个 step（§5.1）：welcome / command / home。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StartStep {
    /// 发一条欢迎消息（文案 + 键盘按钮）。
    Welcome,
    /// 跑某条命令。
    Command { command: String },
    /// 打开主页（单层按钮列表）。
    Home,
}
