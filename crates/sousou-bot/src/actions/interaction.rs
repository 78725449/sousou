//! Short-lived MenuDoc interaction tokens.
//!
//! Telegram callback data is limited to 64 bytes, so MenuDoc buttons carry only
//! `mi:<token>`. The server-side payload contains the action inputs, origin
//! page/region, and user/chat binding; region pagination reuses the same store.

use sousou_core::{AnnotationsStore};
use std::collections::BTreeMap;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::context::BotRuntimeContext;

pub const INTERACTION_TOKEN_TTL_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InteractionPayload {
    ActionInvocation {
        action_id: String,
        #[serde(default)]
        inputs: BTreeMap<String, Value>,
        #[serde(default)]
        origin_page_id: Option<String>,
        #[serde(default)]
        origin_region_key: Option<String>,
        #[serde(default)]
        origin_button_id: Option<String>,
        uid: i64,
        chat_id: i64,
        expires_at_unix_ms: u64,
    },
    RegionContinuation {
        page_id: String,
        region_key: String,
        #[serde(default)]
        next_inputs: BTreeMap<String, Value>,
        uid: i64,
        chat_id: i64,
        expires_at_unix_ms: u64,
    },
}

impl InteractionPayload {
    pub fn uid(&self) -> i64 {
        match self {
            Self::ActionInvocation { uid, .. } | Self::RegionContinuation { uid, .. } => *uid,
        }
    }

    pub fn chat_id(&self) -> i64 {
        match self {
            Self::ActionInvocation { chat_id, .. } | Self::RegionContinuation { chat_id, .. } => *chat_id,
        }
    }

    pub fn expires_at_unix_ms(&self) -> u64 {
        match self {
            Self::ActionInvocation { expires_at_unix_ms, .. }
            | Self::RegionContinuation { expires_at_unix_ms, .. } => *expires_at_unix_ms,
        }
    }
}

fn now_ms() -> u64 {
    Utc::now().timestamp_millis().max(0) as u64
}

pub fn new_token() -> String {
    // 24 hex chars + "mi:" stays far below Telegram's 64-byte callback limit.
    uuid::Uuid::new_v4().simple().to_string()[..24].to_string()
}

/// Preview renders still mint `mi:` callback data, so the payload has to be
/// readable for preview clicks to resolve; it only gets a shorter TTL.
pub const PREVIEW_INTERACTION_TOKEN_TTL_MS: u64 = 2 * 60 * 60 * 1000;

/// One interaction token produced for a button, awaiting a batched store.
#[derive(Debug, Clone)]
pub struct PendingInteraction {
    pub token: String,
    pub payload: InteractionPayload,
}

#[allow(dead_code)]
pub async fn store(ctx: &BotRuntimeContext, payload: InteractionPayload) -> String {
    let pending = mint_pending(ctx, payload);
    if let Ok(raw) = serde_json::to_string(&pending.payload) {
        let _ = ctx
            .engine
            .storage
            .put_interaction_token(&pending.token, &raw)
            .await;
    }
    pending.token
}

/// Allocate a token + stamped payload without touching storage yet.
pub fn mint_pending(ctx: &BotRuntimeContext, payload: InteractionPayload) -> PendingInteraction {
    let ttl = if ctx.preview {
        PREVIEW_INTERACTION_TOKEN_TTL_MS
    } else {
        INTERACTION_TOKEN_TTL_MS
    };
    mint_pending_with_ttl(payload, ttl)
}

/// Same, but callers decide the TTL — renderers collect tokens first and only
/// hold the ctx at the single [`store_pending`] pass.
pub fn mint_pending_with_ttl(mut payload: InteractionPayload, ttl_ms: u64) -> PendingInteraction {
    let token = new_token();
    let expiry = now_ms().saturating_add(ttl_ms);
    match &mut payload {
        InteractionPayload::ActionInvocation { expires_at_unix_ms, .. }
        | InteractionPayload::RegionContinuation { expires_at_unix_ms, .. } => {
            *expires_at_unix_ms = expiry;
        }
    }
    PendingInteraction { token, payload }
}

/// Write every pending payload in one pass.
///
/// The storage trait has no batched interaction-token put (the generic
/// `put_interaction_token` is a single Redis SETEX / map insert), so the write
/// count is unchanged — but instead of one storage round-trip per button while
/// the page is being built, all of a page's writes are issued together with
/// `join_all` so their latency overlaps.
pub async fn store_pending(ctx: &BotRuntimeContext, pending: Vec<PendingInteraction>) {
    let writes = pending
        .into_iter()
        .filter_map(|item| {
            serde_json::to_string(&item.payload)
                .ok()
                .map(|raw| (item.token, raw))
        })
        .collect::<Vec<_>>();
    if writes.is_empty() {
        return;
    }
    let storage = ctx.engine.storage.as_ref();
    let futures = writes.iter().map(|(token, raw)| async move {
        let _ = storage.put_interaction_token(token, raw).await;
    });
    for _ in futures::future::join_all(futures).await {}
}

pub async fn load(
    ctx: &BotRuntimeContext,
    token: &str,
    uid: i64,
    chat_id: i64,
) -> Result<InteractionPayload, String> {
    let raw = ctx
        .engine
        .storage
        .get_interaction_token(token)
        .await
        .map_err(|e| format!("读取交互令牌失败：{e}"))?
        .ok_or_else(|| "按钮已失效，请重新打开菜单。".to_string())?;
    let payload: InteractionPayload = serde_json::from_str(&raw)
        .map_err(|_| "按钮已失效，请重新打开菜单。".to_string())?;
    // Channel posts are shared by all subscribers: tokens rendered for a channel page
    // carry uid=0 and are bound to the channel chat; the clicking user becomes the actor.
    let uid_ok = payload.uid() == uid || payload.uid() == 0;
    if !uid_ok || payload.chat_id() != chat_id {
        return Err("按钮已失效，请重新打开菜单。".into());
    }
    if payload.expires_at_unix_ms() < now_ms() {
        return Err("按钮已过期，请重新打开菜单。".into());
    }
    // U-3b/S-4：`ActionInvocation` 是一次性动作（支付/写操作），校验通过后立刻消费掉
    // 令牌，避免同一按钮在 24h TTL 内被无限重放。`RegionContinuation` 是分页/区域刷新
    // 语义（可重复点击），保留可重放。消费失败不阻塞本次点击：令牌已通过全部绑定校验。
    if matches!(payload, InteractionPayload::ActionInvocation { .. }) {
        let _ = ctx.engine.storage.take_interaction_token(token).await;
    }
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::test_ctx;
    use sousou_core::StorageRepository;

    #[tokio::test]
    async fn interaction_token_round_trip_and_binding_check() {
        let (ctx, _) = test_ctx(false).await;
        let token = store(
            &ctx,
            InteractionPayload::ActionInvocation {
                action_id: "view.refresh".into(),
                inputs: BTreeMap::new(),
                origin_page_id: Some("cmd:bot:start".into()),
                origin_region_key: None,
                origin_button_id: Some("btn:a".into()),
                uid: 42,
                chat_id: 99,
                expires_at_unix_ms: 0,
            },
        )
        .await;
        let loaded = load(&ctx, &token, 42, 99).await.unwrap();
        assert_eq!(loaded.uid(), 42);
        assert!(load(&ctx, &token, 42, 100).await.is_err());
        assert!(load(&ctx, &token, 43, 99).await.is_err());
    }

    /// U-3b/S-4：`ActionInvocation` 令牌一次性消费——首次点击成功，第二次必然失效。
    #[tokio::test]
    async fn action_invocation_token_is_single_use() {
        let (ctx, storage) = test_ctx(false).await;
        let token = store(
            &ctx,
            InteractionPayload::ActionInvocation {
                action_id: "wallet.buy".into(),
                inputs: BTreeMap::new(),
                origin_page_id: Some("cmd:bot:wallet".into()),
                origin_region_key: None,
                origin_button_id: Some("btn:buy".into()),
                uid: 7,
                chat_id: 8,
                expires_at_unix_ms: 0,
            },
        )
        .await;
        // 第一次点击：校验通过并被消费。
        let first = load(&ctx, &token, 7, 8).await.expect("first click should resolve");
        assert_eq!(first.uid(), 7);
        // 令牌已从存储中移除：重放同一按钮直接失效。
        assert!(
            storage.get_interaction_token(&token).await.unwrap().is_none(),
            "action token must be deleted after the first successful load"
        );
        assert!(load(&ctx, &token, 7, 8).await.is_err(), "replay must fail");
    }

    /// 分页/区域刷新令牌保持可重放：`RegionContinuation` 不能被一次性消费。
    #[tokio::test]
    async fn region_continuation_token_stays_replayable() {
        let (ctx, storage) = test_ctx(false).await;
        let token = store(
            &ctx,
            InteractionPayload::RegionContinuation {
                page_id: "cmd:bot:discover".into(),
                region_key: "分类".into(),
                next_inputs: BTreeMap::new(),
                uid: 42,
                chat_id: 42,
                expires_at_unix_ms: 0,
            },
        )
        .await;
        assert!(load(&ctx, &token, 42, 42).await.is_ok());
        assert!(
            storage.get_interaction_token(&token).await.unwrap().is_some(),
            "region continuation token must survive a load"
        );
        assert!(load(&ctx, &token, 42, 42).await.is_ok(), "second click must still work");
    }
}
