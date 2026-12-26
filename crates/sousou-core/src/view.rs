//! 适配器无关的页面视图契约。
//!
//! 页面/动作结果返回 `PageView` 及按钮/模板元数据；Telegram、后台预览、
//! MiniApp 等接入层各自把同一份视图模型转换为自身协议。

/// 兼容保留：单个按钮的语义种类；具体协议由接入层决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Callback,
    Url,
    WebApp,
    SwitchInline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonSpec {
    pub text: String,
    pub kind: ButtonKind,
    pub target: String,
    /// 来源菜单节点 id（仅菜单树渲染时写入，供后台编排适配器精确映射）。
    pub node_id: Option<i64>,
    /// 稳定节点 key。
    pub node_key: Option<String>,
    /// MenuDoc source button id for stable editor mapping.
    pub source_button_id: Option<String>,
    /// Variable result-region source key for expanded buttons / region controls.
    pub source_region_key: Option<String>,
    /// Variable template key for expanded buttons / region controls.
    pub source_template_key: Option<String>,
    /// Zero-based row index inside an expanded variable template.
    pub source_row_index: Option<u32>,
    /// Dry-run metadata for admin previews: action invoked by this button, if any.
    pub preview_action: Option<String>,
    /// Dry-run metadata for admin previews: bound action inputs.
    pub preview_inputs: Option<std::collections::BTreeMap<String, serde_json::Value>>,
}

impl ButtonSpec {
    /// 动作回调数据的规范编码：`a:<action_id>[:<key=value>...]`。
    pub fn action_data(capability: &str, args: &[&str]) -> String {
        let mut data = String::with_capacity(16);
        data.push_str("a:");
        data.push_str(capability);
        for arg in args {
            data.push(':');
            data.push_str(arg);
        }
        data
    }

    /// 动作按钮：`action_id` 是注册动作 id，`args` 为 `key=value` 片段。
    pub fn action(text: impl Into<String>, capability: &str, args: &[&str]) -> Self {
        Self::callback(text, Self::action_data(capability, args))
    }

    pub fn callback(text: impl Into<String>, data: impl Into<String>) -> Self {
        Self { text: text.into(), kind: ButtonKind::Callback, target: data.into(), node_id: None, node_key: None, source_button_id: None, source_region_key: None, source_template_key: None, source_row_index: None, preview_action: None, preview_inputs: None }
    }

    pub fn url(text: impl Into<String>, url: impl Into<String>) -> Self {
        Self { text: text.into(), kind: ButtonKind::Url, target: url.into(), node_id: None, node_key: None, source_button_id: None, source_region_key: None, source_template_key: None, source_row_index: None, preview_action: None, preview_inputs: None }
    }

    pub fn webapp(text: impl Into<String>, url: impl Into<String>) -> Self {
        Self { text: text.into(), kind: ButtonKind::WebApp, target: url.into(), node_id: None, node_key: None, source_button_id: None, source_region_key: None, source_template_key: None, source_row_index: None, preview_action: None, preview_inputs: None }
    }

    pub fn switch_inline(text: impl Into<String>, query: impl Into<String>) -> Self {
        Self { text: text.into(), kind: ButtonKind::SwitchInline, target: query.into(), node_id: None, node_key: None, source_button_id: None, source_region_key: None, source_template_key: None, source_row_index: None, preview_action: None, preview_inputs: None }
    }

    pub fn with_node_id(mut self, node_id: i64) -> Self {
        self.node_id = Some(node_id);
        self
    }

    /// Bind preview/editor source identity without changing runtime callback data.
    pub fn with_menu_source(
        mut self,
        button_id: Option<&str>,
        region_key: Option<&str>,
        template_key: Option<&str>,
        row_index: Option<u32>,
    ) -> Self {
        self.source_button_id = button_id.map(str::to_string);
        self.source_region_key = region_key.map(str::to_string);
        self.source_template_key = template_key.map(str::to_string);
        self.source_row_index = row_index;
        self
    }

    /// Attach dry-run invocation metadata for admin preview buttons.
    pub fn with_preview_action(
        mut self,
        action_id: impl Into<String>,
        inputs: std::collections::BTreeMap<String, serde_json::Value>,
    ) -> Self {
        self.preview_action = Some(action_id.into());
        self.preview_inputs = (!inputs.is_empty()).then_some(inputs);
        self
    }

    /// Attach dry-run result-region continuation inputs (no action).
    pub fn with_preview_inputs(
        mut self,
        inputs: std::collections::BTreeMap<String, serde_json::Value>,
    ) -> Self {
        self.preview_inputs = Some(inputs);
        self
    }

    pub fn with_node_key(mut self, node_key: impl Into<String>) -> Self {
        self.node_key = Some(node_key.into());
        self
    }
}

/// 页面正文的模板元数据：说明 `body` 由哪个默认模板与哪些动态变量实时渲染而来。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BodyTemplateMeta {
    pub key: String,
    pub template: String,
    pub vars: std::collections::BTreeMap<String, String>,
}

/// 适配器无关的一页内容。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageView {
    pub title: String,
    pub body: String,
    pub rows: Vec<Vec<ButtonSpec>>,
    pub body_template: Option<BodyTemplateMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageViewError {
    EmptyText,
    CallbackTooLong { data: String, len: usize },
    TooManyRows(usize),
    TooManyButtons(usize),
    InvalidUrl(String),
}

impl std::fmt::Display for PageViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyText => write!(f, "page has no text"),
            Self::CallbackTooLong { len, .. } => write!(f, "callback data is {len} bytes, max {MAX_CALLBACK_BYTES}"),
            Self::TooManyRows(n) => write!(f, "keyboard has {n} rows, Telegram allows {MAX_ROWS}"),
            Self::TooManyButtons(n) => write!(f, "keyboard has {n} buttons, Telegram allows {MAX_BUTTONS}"),
            Self::InvalidUrl(url) => write!(f, "invalid button url: {url}"),
        }
    }
}

impl std::error::Error for PageViewError {}

/// 平台上限常量；仍由各接入适配器按自己的能力校验。
pub const MAX_BUTTONS_PER_ROW: usize = 8;
pub const MAX_ROWS: usize = 100;
pub const MAX_BUTTONS: usize = 100;
pub const MAX_CALLBACK_BYTES: usize = 64;

impl PageView {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self { title: title.into(), body: body.into(), rows: Vec::new(), body_template: None }
    }

    pub fn with_rows(mut self, rows: Vec<Vec<ButtonSpec>>) -> Self {
        self.rows = rows.into_iter().filter(|r| !r.is_empty()).collect();
        self
    }

    pub fn row(mut self, buttons: Vec<ButtonSpec>) -> Self {
        if !buttons.is_empty() {
            self.rows.push(buttons);
        }
        self
    }

    pub fn push_row(&mut self, buttons: Vec<ButtonSpec>) {
        if !buttons.is_empty() {
            self.rows.push(buttons);
        }
    }

    pub fn text(&self) -> &str {
        if self.body.is_empty() { &self.title } else { &self.body }
    }

    pub fn validate(&self) -> Result<(), PageViewError> {
        if self.text().trim().is_empty() {
            return Err(PageViewError::EmptyText);
        }
        let mut total = 0usize;
        for row in &self.rows {
            total += row.len();
            for b in row {
                if b.kind == ButtonKind::Callback {
                    let len = b.target.as_bytes().len();
                    if len > MAX_CALLBACK_BYTES {
                        return Err(PageViewError::CallbackTooLong { data: b.target.clone(), len });
                    }
                }
            }
        }
        for row in &self.rows {
            for b in row {
                if matches!(b.kind, ButtonKind::Url | ButtonKind::WebApp)
                    && b.target.parse::<url::Url>().is_err()
                {
                    return Err(PageViewError::InvalidUrl(b.target.clone()));
                }
            }
        }
        if self.rows.len() > MAX_ROWS {
            return Err(PageViewError::TooManyRows(self.rows.len()));
        }
        if total > MAX_BUTTONS {
            return Err(PageViewError::TooManyButtons(total));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_view_rejects_overlong_callbacks() {
        let p = PageView::new("t", "body").row(vec![ButtonSpec::callback("x", "z".repeat(65))]);
        assert!(matches!(p.validate(), Err(PageViewError::CallbackTooLong { .. })));
    }

    #[test]
    fn page_view_prefers_body() {
        let p = PageView::new("标题", "正文");
        assert_eq!(p.text(), "正文");
    }
}