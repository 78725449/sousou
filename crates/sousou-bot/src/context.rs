//! 能力层上下文契约（中性）：能力插件只依赖这个 trait，不接触 Telegram endpoint/token。
//!
//! `BotRuntimeContext` 实现该 trait；接入层/编排层照常使用具体字段，
//! 能力插件函数签名只要求 `&dyn CapabilityContext`。

use std::sync::Arc;

use sousou_core::BotProfileMode;
use sousou_index::SearchEngine;

use crate::brand::Brand;

pub trait CapabilityContext: Send + Sync {
    fn engine(&self) -> &Arc<SearchEngine>;
    fn brand(&self) -> &Brand;
    fn bot_id(&self) -> i64;
    fn bot_username(&self) -> &str;
    fn profile_mode(&self) -> BotProfileMode;
    fn public_base_url(&self) -> Option<&str>;
    fn withdraw_min_cents(&self) -> i64;
    fn payment(&self) -> Option<&Arc<sousou_payments::PaymentService>>;
    fn preview(&self) -> bool;
}
