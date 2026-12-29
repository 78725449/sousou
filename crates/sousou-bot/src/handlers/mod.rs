//! Telegram Bot 更新分发（handler 模块 + 共享 `TgBot` 类型与常量）。

use crate::menu::*;
use crate::page_view::PageView;
use crate::result_views::interpush::render_interpush_landing;
use crate::result_views::search::{render_search_page, PageContext};
use crate::view_support::{clean_title, escape_html, query_token};
use chrono::Utc;
use sousou_core::*;
use sousou_index::SearchEngine;
use std::sync::Arc;
pub(crate) mod action_runtime;
pub(crate) mod action_delivery;
pub(crate) mod action_env;
pub(crate) mod action_ports;
pub mod flow_runtime;
mod preview;
mod membership;
mod reactions;
mod commands;
mod inline;
mod bot_launch;
mod orchestrator;
mod orchestrator_subbots;
mod message;
mod message_group;
mod message_profile;
mod runtime;
pub use runtime::{BotRuntimeContext, INPUT_FIELD_PLACEHOLDER};
pub(crate) use runtime::live_ctx;
pub use orchestrator::MultiBotOrchestrator;
use orchestrator::clone_bot_flow;
use message::handle_message;
use inline::{
    configure_bot_commands, configure_bot_profile, handle_chosen_inline_result, handle_inline_query,
};
pub(crate) use commands::{
    command_args, command_head, ensure_group_settings,
    is_chat_admin, search_text_units, send_search, user_label, SendSearchRequest,
};
pub(crate) use crate::view_support::html_escape;
use membership::{
    handle_channel_post, handle_chat_join_request, handle_chat_member, handle_edited_message,
    handle_my_chat_member,
};
use reactions::{handle_reaction, handle_reaction_count};
pub use preview::{
    preview_action_outcome, preview_bot_menu_page_outcome, preview_bot_menu_root,
    simulate_bot_message, simulate_bot_search_callback, PreviewRequest,
    MenuPreviewButton, MenuPreviewPage, MenuPreviewVar, MenuPreviewOutcome, MenuRootPreview,
};

use teloxide::{
    adaptors::{throttle::Limits, Throttle},
    payloads::{
        AnswerInlineQuerySetters,
        SendMessageSetters, SetChatMenuButtonSetters, SetMyCommandsSetters,
    },
    prelude::*,
    sugar::request::RequestLinkPreviewExt,
    types::{
        BotCommandScope, ChosenInlineResult, InlineKeyboardButton,
        UserId, InlineKeyboardMarkup, InlineQueryResult,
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

#[cfg(test)]
mod tests;
