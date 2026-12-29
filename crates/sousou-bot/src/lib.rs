//! Bot crate 入口：声明模块并转出对外类型。

pub mod actions;
pub mod compose;
pub mod admin_api;
pub mod features;
pub mod ads_delivery;
pub mod body_vars;
pub mod brand;
pub mod brand_resolve;
pub mod callbacks;
pub mod result_views;
pub mod collector;
pub mod commands;
pub mod flows;
pub mod session;
pub mod render;
pub mod ports;
pub mod entry;
pub mod context;
pub mod discover_more;
pub mod group_modules;
pub(crate) mod links;
pub mod page_view;
pub mod profile;
pub mod handlers;
pub mod menu;
pub mod queries;
pub mod jobs;
pub mod managed_bots;
pub mod notify;
pub mod render_frame;
pub mod token_crypto;
pub mod sub_bot;
pub(crate) mod telegram_ui;
pub(crate) mod view_support;

pub use handlers::{BotRuntimeContext, MultiBotOrchestrator};
