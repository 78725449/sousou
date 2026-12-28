//! C-3：消息 reaction 事件（`message_reaction` / `message_reaction_count`）→ 文档 reaction 计数。
//!
//! - `message_reaction_count`（匿名计数，频道帖）：`reactions` 列表里的 `total_count` 之和是绝对值；
//! - `message_reaction`（普通群/频道的单用户增删）：按「新增数 − 撤销数」的增量累加。
//!
//! 只更新已收录的文档（`doc_id = msg:<peer_id>:<msg_id>`，与 Bot 增量采集 / WebMirror / MTProto 一致）；
//! 未收录的消息不建新行——reaction 不是内容，不能凭空造出文档。

use super::*;

/// 匿名 reaction 计数事件的总数：`reactions` 列表里 `total_count` 之和。
/// 抽成纯函数便于单测（真实链路只做 chat→peer 解析与写存储）。
pub(crate) fn reaction_total(counts: &[teloxide::types::ReactionCount]) -> i32 {
    counts
        .iter()
        .map(|r| r.total_count.min(i32::MAX as u64) as i32)
        .fold(0i32, |acc, n| acc.saturating_add(n))
}

/// 单用户 reaction 变更的增量：新列表长度 − 旧列表长度（可负，写入时下限 0）。
pub(crate) fn reaction_delta(old: usize, new: usize) -> i32 {
    (new as i128 - old as i128).clamp(i32::MIN as i128, i32::MAX as i128) as i32
}

/// 用 chat 用户名解析主体 peer_id（没有公开用户名 / 未收录则返回 None）。
async fn peer_id_for_chat(ctx: &BotRuntimeContext, chat: &teloxide::types::Chat) -> Option<i64> {
    let username = chat.username()?;
    let key = sousou_core::peer_identity::normalize_public_username(username);
    if key.is_empty() {
        return None;
    }
    let peer = ctx
        .engine
        .storage
        .find_peer_by_username(&key)
        .await
        .ok()
        .flatten()?;
    Some(peer.id)
}

pub(super) async fn handle_reaction_count(
    ctx: BotRuntimeContext,
    update: teloxide::types::MessageReactionCountUpdated,
) -> std::result::Result<(), teloxide::RequestError> {
    let Some(peer_id) = peer_id_for_chat(&ctx, &update.chat).await else {
        return Ok(());
    };
    let doc_id = format!("msg:{peer_id}:{}", update.message_id.0);
    let total = reaction_total(&update.reactions);
    let _ = crate::features::system::set_document_reactions(ctx.engine.storage.as_ref(), &doc_id, total).await;
    Ok(())
}

pub(super) async fn handle_reaction(
    ctx: BotRuntimeContext,
    update: teloxide::types::MessageReactionUpdated,
) -> std::result::Result<(), teloxide::RequestError> {
    let Some(peer_id) = peer_id_for_chat(&ctx, &update.chat).await else {
        return Ok(());
    };
    let delta = reaction_delta(update.old_reaction.len(), update.new_reaction.len());
    if delta == 0 {
        return Ok(());
    }
    let doc_id = format!("msg:{peer_id}:{}", update.message_id.0);
    let _ = crate::features::system::add_document_reactions(ctx.engine.storage.as_ref(), &doc_id, delta).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use teloxide::types::{ReactionCount, ReactionType};

    fn rc(emoji: &str, total: u64) -> ReactionCount {
        ReactionCount {
            r#type: ReactionType::Emoji { emoji: emoji.to_string() },
            total_count: total,
        }
    }

    #[test]
    fn reaction_total_sums_anonymous_counts_without_overflow() {
        assert_eq!(reaction_total(&[]), 0);
        assert_eq!(reaction_total(&[rc("👍", 3), rc("🔥", 4)]), 7);
        // 溢出保护：单个 total_count 超过 i32 时按 i32::MAX 计，再累加不 panic。
        assert_eq!(reaction_total(&[rc("👍", u64::MAX)]), i32::MAX);
        assert_eq!(reaction_total(&[rc("👍", i32::MAX as u64), rc("🔥", 5)]), i32::MAX);
    }

    #[test]
    fn reaction_delta_is_new_minus_old() {
        assert_eq!(reaction_delta(0, 2), 2);
        assert_eq!(reaction_delta(1, 0), -1);
        assert_eq!(reaction_delta(1, 1), 0);
        assert_eq!(reaction_delta(0, 0), 0);
    }
}
