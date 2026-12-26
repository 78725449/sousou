//! 页面视图构建辅助：模板渲染与通用 view 包装。
//! 能力层只生成中性 PageView；Telegram/后台等接入细节留在适配层。

use crate::context::CapabilityContext;
use crate::page_view::{ButtonSpec, PageView};

/// 中性页面包装：无标题、正文即 text、附加给定键盘行。
/// 走 `PageView::new` + `with_rows` 单一构造路径，不在这里手工拼结构体。
pub(crate) fn view(text: String, rows: Vec<Vec<ButtonSpec>>) -> PageView {
    PageView::new(String::new(), text).with_rows(rows)
}

pub(crate) fn pct_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub(crate) fn fmt_usdt2(cents: i64) -> String {
    format!("{:.2}", cents as f64 / 100.0)
}
pub(crate) fn official_channel_username(ctx: &dyn CapabilityContext) -> String {
    ctx.brand()
        .official_channel
        .trim()
        .trim_start_matches("https://t.me/")
        .trim_start_matches("http://t.me/")
        .trim_start_matches("t.me/")
        .trim_start_matches('@')
        .trim_end_matches('/')
        .to_string()
}

// ── 通用文本/视图辅助（迁自原 render.rs，供能力层与适配层共用）──────────────

/// Deterministic short token for a query, so pagination `callback_data` and `/start`
/// deep-link payloads stay within Telegram's 64-byte limits. The token -> query mapping
/// lives in storage (Redis in production), so buttons keep working across restarts.
pub(crate) fn query_token(query: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(query.trim().as_bytes());
    hex::encode(&h.finalize()[..5]) // 10 hex chars
}

/// X-10：`escape_html` 与 `html_escape` 合并为一个实现——两者都转 `& < > "`。
/// 保留这个名字只是因为调用点很多（>30 处），行为由 `html_escape` 决定。
pub(crate) fn escape_html(s: &str) -> String {
    html_escape(s)
}

/// Leading decoration that crawled post titles are full of ("| ● ◆ 🔥🔥 ...").
pub(crate) fn is_decoration(c: char) -> bool {
    let cp = c as u32;
    c.is_whitespace()
        || "|｜●◆◇•·・-—–_#>»*~=+:：,，.。!！/\\".contains(c)
        || (0x2190..=0x2BFF).contains(&cp) // arrows, shapes, dingbats
        || (0x1F000..=0x1FAFF).contains(&cp) // emoji
        || cp == 0xFE0F
        || cp == 0x200D
}

/// Turns a raw (often first-line-of-post) title into something readable: drops leading
/// decoration and #hashtags, collapses whitespace, and truncates on a character boundary.
pub(crate) fn clean_title(raw: &str, fallback: &str, max_chars: usize) -> String {
    let words: Vec<&str> = raw.split_whitespace().filter(|w| !w.starts_with('#')).collect();
    let joined = words.join(" ");
    let trimmed = joined.trim_start_matches(is_decoration).trim_end_matches(|c: char| c.is_whitespace() || "|｜●◆•·-—".contains(c));
    let base = if trimmed.chars().filter(|c| c.is_alphanumeric()).count() < 2 { fallback.trim() } else { trimmed };
    truncate(base, max_chars)
}

pub(crate) fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// 1234 -> "1234", 65_432 -> "6.5万", 210_000_000 -> "2.1亿".
pub(crate) fn format_count(n: i64) -> String {
    if n >= 100_000_000 {
        format!("{:.1}亿", n as f64 / 100_000_000.0).replace(".0亿", "亿")
    } else if n >= 10_000 {
        format!("{:.1}万", n as f64 / 10_000.0).replace(".0万", "万")
    } else {
        n.to_string()
    }
}

/// Telegram HTML 文本转义：`& < > "` 全部转义（X-10：`"` 也转 `&quot;`，避免属性值
/// 位置的引号逃逸；展示文本里多出的 `&quot;` 对 Telegram HTML 安全无害）。
/// X-10 之后 `escape_html` 只是它的别名。
pub(crate) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 按字符截断，超出加省略号（与既有按钮/文案截断行为一致）。
pub(crate) fn truncate_chars(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out
}
