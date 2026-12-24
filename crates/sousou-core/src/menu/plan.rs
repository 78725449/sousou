use chrono::{DateTime, Utc};
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::action::{ActionRef, ActionVerb};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    Bot,
    MiniApp,
    Notify,
    Widget,
    AdminPreview,
}

#[derive(Debug, Clone)]
pub struct RenderContext {
    pub bot_username: String,
    pub bot_id: i64,
    pub user_id: i64,
    pub display_name: String,
    pub role: String,
    pub chat_type: String,
    pub surface: String,
    pub preview: bool,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RenderButtonAction {
    Callback { data: String },
    Url { url: String },
    Webapp { url: String },
    SwitchInline { query: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderButton {
    pub label: String,
    pub action: RenderButtonAction,
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub node_key: Option<String>,
    #[serde(default)]
    pub action_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderBlock {
    pub block_key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub data: Value,
}

/// 渲染阶段保留的正文模板元数据：让页面正文可还原为 token 模板，
/// 也让上层在不重跑业务渲染的情况下应用页面级正文覆盖。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderBodyTemplate {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub default_template: String,
    #[serde(default)]
    pub template: String,
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderPlan {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub blocks: Vec<RenderBlock>,
    #[serde(default)]
    pub rows: Vec<Vec<RenderButton>>,
    #[serde(default)]
    pub capability: Option<String>,
    #[serde(default)]
    pub page_key: Option<String>,
    #[serde(default)]
    pub node_key: Option<String>,
    #[serde(default)]
    pub new_message: bool,
    #[serde(default)]
    pub body_template: Option<RenderBodyTemplate>,
}

impl RenderPlan {
    pub fn simple(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            ..Self::default()
        }
    }

    pub fn row(mut self, row: Vec<RenderButton>) -> Self {
        if !row.is_empty() {
            self.rows.push(row);
        }
        self
    }

    pub fn push_row(&mut self, row: Vec<RenderButton>) {
        if !row.is_empty() {
            self.rows.push(row);
        }
    }

    pub fn callback_button(
        label: impl Into<String>,
        data: impl Into<String>,
        style: impl Into<String>,
    ) -> RenderButton {
        RenderButton {
            label: label.into(),
            action: RenderButtonAction::Callback { data: data.into() },
            style: style.into(),
            node_key: None,
            action_key: None,
        }
    }

    pub fn full_text(&self) -> String {
        if self.blocks.is_empty() {
            return self.body.clone();
        }
        let mut out = self.body.clone();
        for b in &self.blocks {
            if !out.is_empty() && !b.html.is_empty() {
                out.push_str("\n\n");
            }
            if !b.title.is_empty() {
                out.push_str("<b>");
                out.push_str(&escape_html(&b.title));
                out.push_str("</b>");
                if !b.html.is_empty() {
                    out.push('\n');
                }
            }
            out.push_str(&b.html);
        }
        out
    }
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionInvocation {
    pub action_key: String,
    #[serde(default)]
    pub node_key: Option<String>,
    #[serde(default)]
    pub page_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ActionOutcome {
    Render(RenderPlan),
    Toast(String),
    Prompt { schema: Value },
    Close,
}

#[derive(Debug, Clone)]
pub struct ActionContext {
    pub action: ActionRef,
    pub args: super::action::ActionArgs,
    pub node_key: Option<String>,
    pub page_key: Option<String>,
    pub user_id: i64,
    pub display_name: String,
    pub preview: bool,
}

impl ActionContext {
    pub fn verb(&self) -> ActionVerb {
        self.action.verb
    }
}
