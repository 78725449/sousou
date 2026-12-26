//! Short-lived MenuDoc interaction tokens.
//!
//! Telegram callback data is limited to 64 bytes, so MenuDoc buttons carry only
//! `mi:<token>`. The server-side payload contains the action inputs, origin
//! page/region, and user/chat binding; region pagination reuses the same store.

use std::collections::BTreeMap;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::handlers::BotRuntimeContext;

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

pub async fn store(ctx: &BotRuntimeContext, mut payload: InteractionPayload) -> String {
    let token = new_token();
    let expiry = now_ms().saturating_add(INTERACTION_TOKEN_TTL_MS);
    match &mut payload {
        InteractionPayload::ActionInvocation { expires_at_unix_ms, .. }
        | InteractionPayload::RegionContinuation { expires_at_unix_ms, .. } => {
            *expires_at_unix_ms = expiry;
        }
    }
    if !ctx.preview {
        if let Ok(raw) = serde_json::to_string(&payload) {
            let _ = ctx.engine.storage.put_interaction_token(&token, &raw).await;
        }
    }
    token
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
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::test_ctx;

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
}
