//! MTProto 关键词搜索的执行链路：解析目标 peer → 发关键词 → 等机器人回复 → 翻页收集。
//!
//! 由 `source_adapters.rs`（父模块）`mod source_mtproto;` 挂载；回复解析在
//! `source_reply_parse.rs`（本文件只做 IO 与流程编排，解析规则不在这里）。
//! 所有网络动作都在调用方已取得的 executor 租约内进行（租约在 `source_adapters` 的
//! `MtprotoKeywordSource::execute_keyword_search` 里取与释放）。

use super::source_reply_parse::{
    append_hits, has_result_content, message_signature, message_view, parse_reply, SearchHit,
};
use grammers_client::message::{InputMessage, Message as GrammersMessage};
use grammers_client::peer::Peer as GrammersPeer;
use grammers_client::Client;
use grammers_mtsender::InvocationError;
use grammers_session::types::{PeerId, PeerRef};
use grammers_tl_types as tl;
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::{sleep, Instant as TokioInstant};
use tracing::warn;

/// 远程执行阶段的错误：给用户看的消息 + 触发它的 `InvocationError`（有则回写账号状态）。
pub(super) struct RemoteErr {
    pub(super) msg: String,
    pub(super) invocation: Option<InvocationError>,
}

impl RemoteErr {
    pub(super) fn invocation(stage: &str, err: InvocationError) -> Self {
        Self {
            msg: format!("{stage}: {err}"),
            invocation: Some(err),
        }
    }
    pub(super) fn msg(stage: &str, detail: impl std::fmt::Display) -> Self {
        Self {
            msg: format!("{stage}: {detail}"),
            invocation: None,
        }
    }
}

pub(super) struct RemoteSearch {
    pub(super) hits: Vec<SearchHit>,
    pub(super) pages: i32,
    pub(super) reply_text: String,
}

/// 一次远程搜索的目标上下文：解析校验后的 peer 引用 + 当前账号 id。
struct ResolvedSearchTarget {
    peer_ref: PeerRef,
    me_id: PeerId,
}

/// 阶段 1：解析 `@username` → 校验目标类型（Bot / 群组）→ 取 peer 引用 → 取当前账号 id。
async fn resolve_search_target(
    client: &Client,
    target_username: &str,
    expect_bot: bool,
) -> std::result::Result<ResolvedSearchTarget, RemoteErr> {
    let resolved = client
        .resolve_username(target_username)
        .await
        .map_err(|e| RemoteErr::invocation("解析渠道目标失败", e))?
        .ok_or_else(|| RemoteErr::msg("渠道目标不存在", format!("@{target_username}")))?;
    if expect_bot {
        if !matches!(&resolved, GrammersPeer::User(u) if u.is_bot()) {
            return Err(RemoteErr::msg(
                "第三方 Bot 渠道目标不是机器人账号",
                format!("@{target_username}"),
            ));
        }
    } else if matches!(&resolved, GrammersPeer::User(_)) {
        return Err(RemoteErr::msg(
            "搜索群组渠道目标不是群组/频道",
            format!("@{target_username}"),
        ));
    }
    let peer_ref = resolved
        .to_ref()
        .await
        .map_err(|e| RemoteErr::msg("获取目标 peer 引用失败", e))?
        .ok_or_else(|| RemoteErr::msg("无法获取目标 peer 引用", format!("@{target_username}")))?;
    let me_id = client
        .get_me()
        .await
        .map_err(|e| RemoteErr::invocation("获取当前账号失败", e))?
        .id();
    Ok(ResolvedSearchTarget { peer_ref, me_id })
}

/// 阶段 2：可选发 /start → 发关键词 → 在 deadline 内轮询，挑出机器人回复消息。
async fn send_keyword_and_await_reply(
    client: &Client,
    target: &ResolvedSearchTarget,
    target_username: &str,
    expect_bot: bool,
    keyword: &str,
    timeout_secs: i32,
    send_start: bool,
) -> std::result::Result<GrammersMessage, RemoteErr> {
    let peer_ref = target.peer_ref;
    let me_id = target.me_id;
    if send_start && expect_bot {
        client
            .send_message(peer_ref, InputMessage::new().text("/start"))
            .await
            .map_err(|e| RemoteErr::invocation("发送 /start 失败", e))?;
        sleep(Duration::from_secs(1)).await;
    }

    let sent = client
        .send_message(peer_ref, InputMessage::new().text(keyword.to_string()))
        .await
        .map_err(|e| RemoteErr::invocation("发送关键词失败", e))?;
    let sent_id = sent.id();
    let timeout = timeout_secs.max(5) as u64;
    let deadline = TokioInstant::now() + Duration::from_secs(timeout);

    let reply = loop {
        let mut iter = client.iter_messages(peer_ref).limit(30);
        let mut best: Option<GrammersMessage> = None;
        let mut fallback: Option<GrammersMessage> = None;
        loop {
            let next = iter
                .next()
                .await
                .map_err(|e| RemoteErr::invocation("读取搜索结果消息失败", e))?;
            let Some(m) = next else { break };
            if m.id() <= sent_id {
                break;
            }
            if m.sender_id() == Some(me_id) {
                continue;
            }
            let sender_known = m.sender().is_some();
            let sender_is_bot = matches!(m.sender(), Some(GrammersPeer::User(u)) if u.is_bot());
            if sender_known && !sender_is_bot {
                continue;
            }
            if has_result_content(&m, target_username) {
                if best.as_ref().map(|b| m.id() < b.id()).unwrap_or(true) {
                    best = Some(m);
                }
            } else if fallback.as_ref().map(|b| m.id() < b.id()).unwrap_or(true) {
                fallback = Some(m);
            }
        }
        if let Some(m) = best {
            break m;
        }
        if TokioInstant::now() >= deadline {
            if let Some(m) = fallback {
                break m;
            }
            return Err(RemoteErr::msg(
                "等待搜索机器人回复超时",
                format!("{timeout}s"),
            ));
        }
        sleep(Duration::from_millis(600)).await;
    };
    Ok(reply)
}

/// 阶段 3：首页回复 → 结果条目，并按回复里的回调按钮翻页（受 `max_pages` 约束）。
async fn collect_search_pages(
    client: &Client,
    peer_ref: PeerRef,
    first_reply: &GrammersMessage,
    target_username: &str,
    max_pages: i32,
    timeout_secs: i32,
) -> RemoteSearch {
    let reply_text: String = first_reply.text().chars().take(500).collect();
    let mut parsed = parse_reply(&message_view(first_reply), target_username);
    let mut seen = HashSet::new();
    let mut hits = Vec::new();
    append_hits(&mut hits, &mut seen, parsed.hits);
    let mut pages = 1i32;
    let mut msg_id = first_reply.id();
    let mut signature = message_signature(first_reply);
    let mut next_callback = parsed.next_callback.take();
    let max_pages = max_pages.max(1);

    while let Some(data) = next_callback.take() {
        if pages >= max_pages {
            break;
        }
        let req = tl::functions::messages::GetBotCallbackAnswer {
            game: false,
            peer: tl::enums::InputPeer::from(&peer_ref),
            msg_id,
            data: Some(data),
            password: None,
        };
        if let Err(e) = client.invoke(&req).await {
            warn!("翻页按钮点击失败（停止在第 {pages} 页）: {e}");
            break;
        }
        let Some(updated) = wait_for_next_page(
            client,
            peer_ref,
            msg_id,
            &signature,
            timeout_secs,
            target_username,
        )
        .await
        else {
            break;
        };
        let page_parsed = parse_reply(&message_view(&updated), target_username);
        append_hits(&mut hits, &mut seen, page_parsed.hits);
        signature = message_signature(&updated);
        msg_id = updated.id();
        next_callback = page_parsed.next_callback;
        pages += 1;
    }

    RemoteSearch {
        hits,
        pages,
        reply_text,
    }
}

pub(super) async fn remote_keyword_search(
    client: &Client,
    target_username: &str,
    expect_bot: bool,
    keyword: &str,
    max_pages: i32,
    timeout_secs: i32,
    send_start: bool,
) -> std::result::Result<RemoteSearch, RemoteErr> {
    let target = resolve_search_target(client, target_username, expect_bot).await?;
    let reply = send_keyword_and_await_reply(
        client,
        &target,
        target_username,
        expect_bot,
        keyword,
        timeout_secs,
        send_start,
    )
    .await?;
    Ok(collect_search_pages(
        client,
        target.peer_ref,
        &reply,
        target_username,
        max_pages,
        timeout_secs,
    )
    .await)
}

async fn wait_for_next_page(
    client: &Client,
    peer_ref: PeerRef,
    msg_id: i32,
    old_signature: &str,
    timeout_secs: i32,
    target_username: &str,
) -> Option<GrammersMessage> {
    let timeout = timeout_secs.max(5) as u64;
    let deadline = TokioInstant::now() + Duration::from_secs(timeout);
    let mut round = 0u32;
    loop {
        sleep(Duration::from_millis(500)).await;
        round += 1;
        if let Ok(rows) = client.get_messages_by_id(peer_ref, &[msg_id]).await
            && let Some(Some(m)) = rows.first()
            && message_signature(m) != old_signature
        {
            return Some(m.clone());
        }
        if round.is_multiple_of(2) {
            let mut iter = client.iter_messages(peer_ref).limit(6);
            while let Ok(Some(m)) = iter.next().await {
                if m.id() <= msg_id {
                    break;
                }
                let sender_ok =
                    matches!(m.sender(), Some(GrammersPeer::User(u)) if u.is_bot())
                        || m.sender().is_none();
                if sender_ok && has_result_content(&m, target_username) {
                    return Some(m);
                }
            }
        }
        if TokioInstant::now() >= deadline {
            return None;
        }
    }
}
