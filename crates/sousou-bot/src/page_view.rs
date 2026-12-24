//! 唯一页面契约（PageView）。
//!
//! 业务能力只产出 `PageView`，不直接拼 Telegram 键盘，也不直接写 HTML/JSON。
//! 三个前端适配器各自消费同一份 `PageView`：
//! - Telegram 适配器 → 消息正文 + InlineKeyboard；
//! - MiniApp 适配器 → 现有主题组件（搜索页热榜 / 发现页保持既有 UI，仅数据同源）；
//! - 后台编排适配器 → 与 Telegram 适配器同构的真实预览。
//!
//! 所有页面渲染器直接产出 `PageView`；本模块不含任何旧键盘桥接。

use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};

/// 回调命名空间：`m:<menu_hash>:<node_id>`，菜单树版本变化即自然失效旧按钮。
pub const CB_MENU: &str = "m";
/// 回调命名空间：`a:<capability_id>:<args>`，能力动作统一入口。
pub const CB_ACTION: &str = "a";
/// 搜索分页会话（SOSO 既有行为，保留）。
pub const CB_SEARCH: &str = "s";
/// 群管状态机（itboy 式 `g:<chat_id>:<page>:<action>`，保留）。
pub const CB_GROUP: &str = "g";

pub fn menu_callback(menu_hash: &str, node_id: i64) -> String {
    format!("{CB_MENU}:{menu_hash}:{node_id}")
}

pub fn action_callback(capability_id: &str, args: &str) -> String {
    if args.is_empty() {
        format!("{CB_ACTION}:{capability_id}")
    } else {
        format!("{CB_ACTION}:{capability_id}:{args}")
    }
}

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
    /// 来源菜单节点 id（仅菜单树渲染时写入，供后台编排适配器精确映射；Telegram/MiniApp 适配器忽略）。
    pub node_id: Option<i64>,
    /// v3 stable node key (<=12 base62 chars).
    pub node_key: Option<String>,
}

impl ButtonSpec {
    pub fn callback(text: impl Into<String>, data: impl Into<String>) -> Self {
        Self { text: text.into(), kind: ButtonKind::Callback, target: data.into(), node_id: None, node_key: None }
    }

    pub fn url(text: impl Into<String>, url: impl Into<String>) -> Self {
        Self { text: text.into(), kind: ButtonKind::Url, target: url.into(), node_id: None, node_key: None }
    }

    pub fn webapp(text: impl Into<String>, url: impl Into<String>) -> Self {
        Self { text: text.into(), kind: ButtonKind::WebApp, target: url.into(), node_id: None, node_key: None }
    }

    pub fn switch_inline(text: impl Into<String>, query: impl Into<String>) -> Self {
        Self { text: text.into(), kind: ButtonKind::SwitchInline, target: query.into(), node_id: None, node_key: None }
    }

    pub fn with_node_id(mut self, node_id: i64) -> Self {
        self.node_id = Some(node_id);
        self
    }

    pub fn with_node_key(mut self, node_key: impl Into<String>) -> Self {
        self.node_key = Some(node_key.into());
        self
    }
}

/// 页面正文的模板元数据：说明 `body` 由哪个默认模板（含 `{变量}` token）与哪些动态变量实时渲染而来。
/// Telegram/MiniApp 适配器只读 `body`；后台编排器利用它把所有页面统一还原成可编辑的 token 模板。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BodyTemplateMeta {
    /// 模板键（root / start_hint / submenu / hot_keywords / 各 builtin page key …），决定可用动态变量集合。
    pub key: String,
    /// 内置默认模板（含 `{配置变量}` 与 `{动态变量}` 占位）。
    pub default_template: String,
    /// 本次实际使用的模板（页面/节点正文覆盖存在时覆盖默认模板）。
    pub template: String,
    /// 本次渲染用到的动态变量值（HTML 安全；由页面渲染器提供）。
    pub vars: std::collections::BTreeMap<String, String>,
}

/// 适配器无关的一页内容。`title` 只用于导航/预览元数据，`body` 才是消息正文。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageView {
    pub title: String,
    pub body: String,
    pub rows: Vec<Vec<ButtonSpec>>,
    /// 产出本页的能力 id（用于埋点、权限与三个适配器对齐）。
    pub capability: Option<&'static str>,
    /// 正文模板元数据（仅模板驱动的页面有；供后台编排器把正文还原为 token 模板）。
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
            Self::CallbackTooLong { data, len } => {
                write!(f, "callback_data {len} bytes exceeds 64: {data}")
            }
            Self::TooManyRows(n) => write!(f, "keyboard has {n} rows, Telegram allows 100"),
            Self::TooManyButtons(n) => write!(f, "keyboard has {n} buttons, Telegram allows 100"),
            Self::InvalidUrl(url) => write!(f, "invalid button url: {url}"),
        }
    }
}

impl std::error::Error for PageViewError {}

/// Telegram 限制：每行 ≤ 8 个按钮，整盘 ≤ 100 个按钮、≤ 100 行，callback_data ≤ 64 字节。
pub const MAX_BUTTONS_PER_ROW: usize = 8;
pub const MAX_ROWS: usize = 100;
pub const MAX_BUTTONS: usize = 100;
pub const MAX_CALLBACK_BYTES: usize = 64;

impl PageView {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self { title: title.into(), body: body.into(), rows: Vec::new(), capability: None, body_template: None }
    }

    pub fn with_capability(mut self, id: &'static str) -> Self {
        self.capability = Some(id);
        self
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

    /// 用于消息发送的正文：优先 `body`，为空时退回 `title`。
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

    /// Telegram 适配器：唯一把 PageView 变成消息与键盘的地方。
    pub fn into_telegram(self) -> Result<(String, InlineKeyboardMarkup), PageViewError> {
        let text = self.text().to_string();
        let mut rows = Vec::with_capacity(self.rows.len());
        for row in self.rows {
            let mut out = Vec::with_capacity(row.len());
            for b in row {
                let button = match b.kind {
                    ButtonKind::Callback => InlineKeyboardButton::callback(b.text, b.target),
                    ButtonKind::Url => InlineKeyboardButton::url(
                        b.text,
                        b.target
                            .parse()
                            .map_err(|_| PageViewError::InvalidUrl(b.target.clone()))?,
                    ),
                    ButtonKind::WebApp => InlineKeyboardButton::web_app(
                        b.text,
                        teloxide::types::WebAppInfo {
                            url: b.target
                                .parse()
                                .map_err(|_| PageViewError::InvalidUrl(b.target.clone()))?,
                        },
                    ),
                    ButtonKind::SwitchInline => {
                        InlineKeyboardButton::switch_inline_query_current_chat(b.text, b.target)
                    }
                };
                out.push(button);
            }
            rows.push(out);
        }
        Ok((text, InlineKeyboardMarkup::new(rows)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_callbacks_are_versioned_and_bounded() {
        let data = menu_callback("0123456789", 42);
        assert_eq!(data, "m:0123456789:42");
        assert!(data.len() <= MAX_CALLBACK_BYTES);
    }

    #[test]
    fn page_view_rejects_overlong_callbacks() {
        let p = PageView::new("t", "body").row(vec![ButtonSpec::callback("x", "z".repeat(65))]);
        assert!(matches!(p.validate(), Err(PageViewError::CallbackTooLong { .. })));
    }

    #[test]
    fn telegram_adapter_renders_same_rows() {
        let p = PageView::new("标题", "正文")
            .with_capability("search.keyword")
            .row(vec![ButtonSpec::callback("🔍 搜索", "a:search.keyword:q")])
            .row(vec![ButtonSpec::url("打开", "https://t.me/x")]);
        let (text, kb) = p.into_telegram().unwrap();
        assert_eq!(text, "正文");
        assert_eq!(kb.inline_keyboard.len(), 2);
    }
}

