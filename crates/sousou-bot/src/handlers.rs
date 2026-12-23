use crate::input::{InputKind, PendingInput, PendingInputs, INPUT_TTL};
use crate::menu::*;
use crate::page_view::PageView;
use crate::pages::*;
use crate::render::{build_search_tracked_links, clean_title, escape_html, query_token, render_search_page, PageContext};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sousou_algo::SafetySentinel;
use sousou_core::*;
use sousou_crawler::SnowballTarget;
use sousou_index::SearchEngine;
use std::sync::Arc;
mod ad_order;
mod preview;
mod membership;
mod commands;
mod flows;
mod inline;
mod orchestrator;
mod message;
mod runtime;
#[cfg(test)]
mod tests;
pub use runtime::{
    reply_keyboard_action, reply_keyboard_markup, BotRuntimeContext, INPUT_FIELD_PLACEHOLDER,
    REPLY_KEYBOARD,
};
pub(crate) use runtime::live_ctx;
pub use orchestrator::MultiBotOrchestrator;
use orchestrator::clone_bot_flow;
use message::handle_message;
use inline::{
    configure_bot_commands, configure_bot_profile, handle_chosen_inline_result, handle_inline_query,
};
pub(crate) use inline::truncate_chars;
pub(crate) use commands::{
    command_args, command_head, ensure_group_settings, handle_group_admin_command,
    is_chat_admin, parse_group_search_command, search_text_units, send_search, user_label,
};
pub(crate) use flows::{
    html_escape, parse_recharge_amount, report_flow, send_recharge_order, submit_target_flow,
    withdraw_flow,
};
#[cfg(test)]
use flows::withdrawal_chain_for_address;
use membership::{
    handle_channel_post, handle_chat_join_request, handle_chat_member, handle_edited_message,
    handle_my_chat_member,
};
pub use preview::{
    capability_preview_page, preview_bot_menu_page, preview_bot_menu_root, preview_capability,
    preview_menu_root, simulate_bot_message, simulate_bot_search_callback,
    MenuPreviewButton, MenuPreviewPage, MenuPreviewVar, MenuRootPreview,
};
pub(crate) use ad_order::{
    ad_order_cancel, ad_order_confirm, ad_order_creative_start, ad_order_pay, ad_order_start,
    clear_ad_order_draft, set_recharge_return_order, take_recharge_return_order,
};
use ad_order::{ad_order_flow, load_ad_order_draft};
#[cfg(test)]
use ad_order::{ad_order_step_after_keyword, ad_order_step_before_external};

use teloxide::{
    adaptors::{throttle::Limits, Throttle},
    payloads::{
        AnswerInlineQuerySetters, EditMessageTextSetters,
        SendMessageSetters, SetChatMenuButtonSetters, SetMyCommandsSetters,
    },
    prelude::*,
    sugar::request::RequestLinkPreviewExt,
    types::{
        BotCommandScope, ChatPermissions, ChosenInlineResult, InlineKeyboardButton,
        KeyboardButton, KeyboardMarkup, UserId, InlineKeyboardMarkup, InlineQueryResult,
        InlineQueryResultArticle, InlineQueryResultsButton,
        InlineQueryResultsButtonKind, InputMessageContent, InputMessageContentText, MenuButton,
        MessageId, ParseMode, ReplyParameters, WebAppInfo,
    },
};

/// Every bot goes through teloxide's throttle adaptor, which queues sends to stay inside
/// Telegram's documented limits (about 1 msg/s per chat, 20 msg/min per group, ~30 msg/s
/// overall) instead of running into 429s.
pub type TgBot = Throttle<Bot>;

const GROUP_CARD_REFRESH: Duration = Duration::from_secs(6 * 3600);
use url::Url;
use tokio::sync::watch;
use tokio::time::Duration;
use tracing::{info, warn};
