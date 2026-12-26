//! Growth-related atomic actions.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}


use crate::context::CapabilityContext;

pub(crate) async fn growth_state(
    ctx: &dyn CapabilityContext,
    chat_id: i64,
) -> serde_json::Value {
    ctx.engine()
        .storage
        .get_setting(&format!("group_growth:{chat_id}"))
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| serde_json::json!({}))
}

pub(crate) async fn growth_flag(ctx: &dyn CapabilityContext, chat_id: i64, key: &str) -> bool {
    growth_state(ctx, chat_id)
        .await
        .get(key)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub(crate) async fn set_growth_flag(
    ctx: &dyn CapabilityContext,
    chat_id: i64,
    key: &str,
    value: bool,
) -> bool {
    let sk = format!("group_growth:{chat_id}");
    let mut cur = growth_state(ctx, chat_id).await;
    if !cur.is_object() {
        cur = serde_json::json!({});
    }
    cur[key] = serde_json::json!(value);
    if key == "self_recommend" && value {
        if cur
            .get("self_recommend_interval_days")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            <= 0
        {
            cur["self_recommend_interval_days"] = serde_json::json!(1);
        }
    }
    ctx.engine().storage.put_setting(&sk, &cur).await.is_ok()
}
