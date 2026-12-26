//! Telegram 接入适配：保留回调命名空间与 Telegram 键盘转换。
//! 页面视图类型本体在 `sousou_core::view`，能力层不依赖本模块的 Telegram 细节。

pub use sousou_core::view::*;

use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};

/// Telegram 适配器：唯一把中性视图转成 Telegram 消息与键盘的地方。
pub trait PageViewTelegramExt {
    fn into_telegram(self) -> Result<(String, InlineKeyboardMarkup), PageViewError>;
}

impl PageViewTelegramExt for PageView {
    fn into_telegram(self) -> Result<(String, InlineKeyboardMarkup), PageViewError> {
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
    fn telegram_adapter_renders_neutral_page_view() {
        let p = PageView::new("标题", "正文")
            .row(vec![ButtonSpec::callback("🔍 搜索", "a:search.keyword:q")])
            .row(vec![ButtonSpec::url("打开", "https://t.me/x")]);
        let (text, kb) = p.into_telegram().unwrap();
        assert_eq!(text, "正文");
        assert_eq!(kb.inline_keyboard.len(), 2);
    }
}