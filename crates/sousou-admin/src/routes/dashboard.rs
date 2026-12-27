//! 前端静态资源路由：后台控制台（`admin/`）与 Telegram Mini App（`feed`）的
//! HTML / CSS / JS 嵌入与 CSP 响应。

use axum::{
    extract::Path,
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
};

pub(crate) const DASHBOARD_HTML: &str = include_str!("../admin/index.html");
pub(crate) const DASHBOARD_CSS: &str = include_str!("../admin/admin.css");
pub(crate) const DASHBOARD_JS: &str = include_str!("../admin/admin.js");

/// The console renders crawled, attacker-controlled text, so the page runs under a
/// strict CSP: scripts only from our own origin and Trusted Types enforced, which turns
/// any accidental string-to-innerHTML into a hard error instead of an XSS.
pub(crate) const DASHBOARD_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
    img-src 'self' data:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; \
    require-trusted-types-for 'script'; trusted-types 'none'";
pub(crate) const FEED_HTML: &str = include_str!("../feed.html");
pub(crate) const FEED_JS: &str = include_str!("../feed.js");

/// The feed runs inside Telegram (and is framed by Telegram Web), loads Telegram's SDK and
/// renders crawled text: own scripts plus telegram.org only, no inline script.
pub(crate) const FEED_CSP: &str = "default-src 'none'; script-src 'self' https://telegram.org; style-src 'self' 'unsafe-inline'; \
    connect-src 'self'; img-src 'self' data: https:; base-uri 'none'; form-action 'none'";

pub(crate) async fn serve_dashboard() -> impl IntoResponse {
    (
        [
            (header::CONTENT_SECURITY_POLICY, DASHBOARD_CSP),
            (header::X_FRAME_OPTIONS, "DENY"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Html(DASHBOARD_HTML),
    )
}

pub(crate) async fn serve_dashboard_css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        DASHBOARD_CSS,
    )
}

pub(crate) async fn serve_dashboard_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        DASHBOARD_JS,
    )
}

/// ????????? ES Module?????????????????????????
pub(crate) fn dashboard_module(path: &str) -> Option<&'static str> {
    Some(match path {
        "core.js" => include_str!("../admin/js/core.js"),
        "navigation.js" => include_str!("../admin/js/navigation.js"),
        "shell.js" => include_str!("../admin/js/shell.js"),
        "views/dashboard.js" => include_str!("../admin/js/views/dashboard.js"),
        "views/ads.js" => include_str!("../admin/js/views/ads.js"),
        "views/finance.js" => include_str!("../admin/js/views/finance.js"),
        "views/users.js" => include_str!("../admin/js/views/users.js"),
        "views/collection.js" => include_str!("../admin/js/views/collection.js"),
        "views/rules.js" => include_str!("../admin/js/views/rules.js"),
        "views/ranking.js" => include_str!("../admin/js/views/ranking.js"),
        "views/system.js" => include_str!("../admin/js/views/system.js"),
        "views/bot_menu.js" => include_str!("../admin/js/views/bot_menu.js"),
        "views/menu_editor/state.js" => include_str!("../admin/js/views/menu_editor/state.js"),
        "views/menu_editor/phone.js" => include_str!("../admin/js/views/menu_editor/phone.js"),
        "views/menu_editor/context.js" => include_str!("../admin/js/views/menu_editor/context.js"),
        "views/menu_editor/inspector.js" => include_str!("../admin/js/views/menu_editor/inspector.js"),
        "views/menu_editor/token_editor.js" => include_str!("../admin/js/views/menu_editor/token_editor.js"),
        "views/menu_editor/drag.js" => include_str!("../admin/js/views/menu_editor/drag.js"),
        "views/bots.js" => include_str!("../admin/js/views/bots.js"),
        _ => return None,
    })
}

pub(crate) async fn serve_dashboard_module(Path(path): Path<String>) -> Response {
    let Some(source) = dashboard_module(&path) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        source,
    )
        .into_response()
}

pub(crate) async fn serve_feed_app() -> impl IntoResponse {
    (
        [
            (header::CONTENT_SECURITY_POLICY, FEED_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Html(FEED_HTML),
    )
}

pub(crate) async fn serve_feed_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        FEED_JS,
    )
}
