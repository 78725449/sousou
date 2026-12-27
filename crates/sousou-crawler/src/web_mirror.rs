use crate::discovery::{extract_snowball_targets, SnowballTarget};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use scraper::{ElementRef, Html, Selector};
use sousou_core::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use tracing::warn;

/// What a public `t.me/<name>` handle turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountKind {
    /// Broadcast channel; messages are readable through `t.me/s/`.
    Channel,
    /// Public group: only its card (title, about, member count) is public.
    Group,
    Bot,
    /// A personal account.
    User,
}

impl AccountKind {
    pub fn is_indexable(self) -> bool {
        matches!(self, AccountKind::Channel | AccountKind::Group)
    }

    pub fn label(self) -> &'static str {
        match self {
            AccountKind::Channel => "channel",
            AccountKind::Group => "group",
            AccountKind::Bot => "bot",
            AccountKind::User => "user",
        }
    }
}

#[derive(Debug, Clone)]
pub struct WebMirrorCrawlOutput {
    pub kind: AccountKind,
    /// Set when the handle crawled is a secondary username: Telegram channels can own
    /// several usernames, and message permalinks (`data-post`) always use the primary one.
    pub primary_username: Option<String>,
    pub peer: TgPeer,
    pub documents: Vec<IndexedDocument>,
    pub forward_usernames: Vec<String>,
    pub snowball_targets: Vec<SnowballTarget>,
    /// 历史翻页是否完整结束（到达起点/无更早消息，或达到 `max_messages` 上限）。
    /// 抓取中途失败为 false，用于 F（全量收录）完成判定。
    pub history_complete: bool,
}

/// Pause between history pages of one channel, so a deep crawl stays polite.
#[cfg(not(test))]
const PAGE_DELAY: Duration = Duration::from_millis(1000);
#[cfg(test)]
const PAGE_DELAY: Duration = Duration::from_millis(10);
/// How long every worker backs off after t.me answers 429 Too Many Requests.
const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(90);

/// Channel 1: Stateless HTTP scraper over `https://t.me/s/{username}`.
/// Zero MTProto account usage, zero FLOOD_WAIT risk, extracts video durations, file sizes,
/// view counts, forward origins (for TGCred graph!), and snowball links.
pub struct WebMirrorScraper {
    base_url: String,
    http: reqwest::Client,
    max_messages: usize,
    /// Shared by all workers: no request goes out before this instant after a 429.
    cooldown_until: Mutex<Option<Instant>>,
}

impl WebMirrorScraper {
    pub fn new(max_messages: usize) -> Self {
        Self::with_base_url("https://t.me", max_messages)
    }

    /// 允许部署时指向同协议镜像/测试服务器；默认仍是 https://t.me。
    pub fn with_base_url(base_url: impl Into<String>, max_messages: usize) -> Self {
        sousou_bootstrap::ensure_tls_provider();
        let http = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) AppleWebKit/537.36 Chrome/128.0 Safari/537.36")
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_default();
        Self {
            http,
            max_messages,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            cooldown_until: Mutex::new(None),
        }
    }
    async fn fetch_page(&self, username: &str, before: Option<i64>) -> Result<String> {
        let wait = self
            .cooldown_until
            .lock()
            .and_then(|t| t.checked_duration_since(Instant::now()));
        if let Some(wait) = wait {
            tokio::time::sleep(wait).await;
        }
        let url = match before {
            Some(id) => format!("{}/s/{username}?before={id}", self.base_url),
            None => format!("{}/s/{username}", self.base_url),
        };
        let resp = self
            .http
            .get(&url)
            // English page text, so the account-kind and counter parsing below stays stable.
            .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.8")
            .send()
            .await
            .map_err(|e| SousouError::Crawler(format!("t.me/s/{username} request failed: {e}")))?;
        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            *self.cooldown_until.lock() = Some(Instant::now() + RATE_LIMIT_COOLDOWN);
            warn!("t.me rate limited the web mirror; pausing for {}s", RATE_LIMIT_COOLDOWN.as_secs());
            return Err(SousouError::Crawler("t.me rate limited (429)".into()));
        }
        if !resp.status().is_success() {
            return Err(SousouError::Crawler(format!("t.me/s/{username} returned {}", resp.status())));
        }
        resp.text()
            .await
            .map_err(|e| SousouError::Crawler(format!("t.me/s/{username} body read failed: {e}")))
    }

    /// Crawls a public handle. Channels are paged backwards through history (`?before=`)
    /// until `max_messages`, the start of the channel, or `stop_at_msg_id` (the newest
    /// message already indexed, so refresh crawls only fetch what is new).
    pub async fn crawl_public_channel(&self, username: &str, stop_at_msg_id: i64) -> Result<WebMirrorCrawlOutput> {
        let first = self.crawl_first_page(username).await?;
        Ok(self.crawl_history(username, first, stop_at_msg_id).await)
    }

    /// The card and newest page only: enough to classify, gate and review a chat before
    /// spending a dozen page fetches on history that would be thrown away.
    pub async fn crawl_first_page(&self, username: &str) -> Result<WebMirrorCrawlOutput> {
        let clean = username.trim().trim_start_matches('@').to_ascii_lowercase();
        let first = self.fetch_page(&clean, None).await?;
        let mut out = Self::parse_mirror_html(&clean, &first, self.max_messages)?;
        if out.kind == AccountKind::Channel && !out.documents.is_empty() {
            finalize(&mut out);
        }
        Ok(out)
    }

    /// Pages back from `out` (a first page) until `max_messages`, the start of the
    /// channel, or `stop_at_msg_id` (the newest message already indexed).
    pub async fn crawl_history(&self, username: &str, mut out: WebMirrorCrawlOutput, stop_at_msg_id: i64) -> WebMirrorCrawlOutput {
        let clean = username.trim().trim_start_matches('@').to_ascii_lowercase();
        if out.kind != AccountKind::Channel {
            return out;
        }
        if out.documents.is_empty() {
            // 空频道没有历史可翻：视为有界历史采集完成。
            out.history_complete = true;
            return out;
        }

        let mut seen: HashSet<String> = out.documents.iter().map(|d| d.doc_id.clone()).collect();
        let mut before = oldest_message_id(&out.documents);
        let mut reached_start = false;
        let mut failed = false;
        while can_page_history(out.documents.len(), self.max_messages, before, stop_at_msg_id) {
            tokio::time::sleep(PAGE_DELAY).await;
            let page = match self.fetch_page(&clean, Some(before)).await {
                Ok(html) => html,
                Err(e) => {
                    warn!("stopping history crawl of @{clean} early: {e}");
                    failed = true;
                    break;
                }
            };
            let Ok(page) = Self::parse_mirror_html(&clean, &page, self.max_messages) else {
                failed = true;
                break;
            };
            let fresh: Vec<IndexedDocument> = page
                .documents
                .into_iter()
                .filter(|d| seen.insert(d.doc_id.clone()))
                .collect();
            let next_before = oldest_message_id(&fresh);
            if fresh.is_empty() || next_before >= before {
                reached_start = true;
                break;
            }
            before = next_before;
            out.documents.extend(fresh);
            out.snowball_targets.extend(page.snowball_targets);
            out.forward_usernames.extend(page.forward_usernames);
        }
        out.documents.truncate(self.max_messages);
        finalize(&mut out);
        let oldest = oldest_message_id(&out.documents);
        out.history_complete = !failed
            && (reached_start
                || !can_page_history(out.documents.len(), self.max_messages, oldest, stop_at_msg_id));
        out
    }

    /// RI-03：从显式 `before_msg_id` 起按 `?before=` 向前抓取有限区间（最多 `max_messages` 条）。
    /// 返回只包含本次区间文档的输出（继承 seed 的 peer/card 元数据）；失败向上抛错，不关闭缺口。
    pub async fn crawl_backfill(
        &self,
        username: &str,
        seed: &WebMirrorCrawlOutput,
        before_msg_id: i64,
        stop_at_msg_id: i64,
        max_messages: usize,
    ) -> Result<WebMirrorCrawlOutput> {
        let clean = username.trim().trim_start_matches('@').to_ascii_lowercase();
        let mut out = seed.clone();
        out.documents.clear();
        out.forward_usernames.clear();
        out.snowball_targets.clear();
        out.history_complete = false;
        if out.kind != AccountKind::Channel || before_msg_id <= 0 {
            out.history_complete = true;
            return Ok(out);
        }
        let limit = max_messages.max(1);
        let mut before = before_msg_id;
        let mut seen: HashSet<String> = HashSet::new();
        let mut reached_start = false;
        while out.documents.len() < limit && before > stop_at_msg_id.max(1) {
            tokio::time::sleep(PAGE_DELAY).await;
            let html = self.fetch_page(&clean, Some(before)).await?;
            let page = Self::parse_mirror_html(&clean, &html, limit)?;
            if page.kind != AccountKind::Channel || page.documents.is_empty() {
                reached_start = true;
                break;
            }
            let fresh: Vec<IndexedDocument> = page
                .documents
                .into_iter()
                .filter(|d| seen.insert(d.doc_id.clone()))
                .collect();
            let next_before = oldest_message_id(&fresh);
            if fresh.is_empty() || next_before >= before {
                reached_start = true;
                break;
            }
            before = next_before;
            out.documents.extend(fresh);
            out.snowball_targets.extend(page.snowball_targets);
            out.forward_usernames.extend(page.forward_usernames);
        }
        out.documents.truncate(limit);
        finalize(&mut out);
        out.history_complete = reached_start || before <= stop_at_msg_id.max(1);
        Ok(out)
    }

    pub fn parse_mirror_html(
        username: &str,
        html_str: &str,
        max_messages: usize,
    ) -> Result<WebMirrorCrawlOutput> {
        let dom = Html::parse_document(html_str);
        let sels = mirror_selectors();

        // `t.me/s/<name>` only renders a message feed for broadcast channels; groups,
        // bots and personal accounts redirect to the plain `t.me/<name>` card instead.
        if dom.select(&sels.channel_info).next().is_none() {
            return Self::parse_profile_card(username, &dom);
        }

        let Some(card) = parse_channel_card(&dom, &sels)? else {
            return Err(SousouError::NotFound(format!(
                "public channel preview not available for @{username}"
            )));
        };

        let peer_id = deterministic_peer_id(username);
        let mut snowball_targets = extract_snowball_targets(&card.about);
        if let Some(desc_el) = dom.select(&sels.desc).next() {
            snowball_targets.extend(link_targets(desc_el, &sels.link, username));
        }
        let mut acc = MirrorAccumulator::default();
        for msg_el in dom.select(&sels.msg).take(max_messages) {
            let msg = parse_message(username, &card.title, peer_id, msg_el, &sels, &mut acc);
            if let Some(msg) = msg {
                acc.documents.push(msg);
            }
        }

        let MirrorAccumulator {
            documents,
            forward_usernames,
            snowball_targets: msg_snowball_targets,
            max_msg_id,
            post_username,
        } = acc;
        snowball_targets.extend(msg_snowball_targets);

        let peer = TgPeer {
            id: peer_id,
            username: Some(username.to_string()),
            invite_hash: None,
            peer_type: "channel".to_string(),
            title: card.title,
            about: card.about,
            member_count: card.member_count,
            online_count: 0,
            avg_views: 0.0,
            active_posters_ratio: 0.0,
            tgcred_score: 0.20,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: PEER_STATUS_INDEXED.to_string(),
            tier: String::new(),
            tier_since: None,
            quality_score: 0.5,
            resident_account_id: None,
            last_crawled_msg_id: max_msg_id,
            last_message_at: None,
            updated_at: Utc::now(),
        };

        let mut out = WebMirrorCrawlOutput {
            kind: AccountKind::Channel,
            primary_username: post_username.filter(|u| u != username),
            peer,
            documents,
            forward_usernames,
            snowball_targets,
            history_complete: false,
        };
        finalize(&mut out);
        Ok(out)
    }

    /// Parses the plain `t.me/<name>` card shown for groups, bots and personal accounts
    /// (and for channels whose web preview is disabled).
    fn parse_profile_card(username: &str, dom: &Html) -> Result<WebMirrorCrawlOutput> {
        let text_of = |css: &str| {
            let sel = Selector::parse(css).unwrap();
            dom.select(&sel)
                .next()
                .map(|e| e.text().collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" "))
        };
        let Some(title) = text_of(".tgme_page_title").filter(|t| !t.is_empty()) else {
            return Err(SousouError::NotFound(format!("no public Telegram page for @{username}")));
        };
        let extra = text_of(".tgme_page_extra").unwrap_or_default();
        let action = text_of(".tgme_action_button_new").unwrap_or_default();
        let about = text_of(".tgme_page_description").unwrap_or_default();
        let kind = classify_profile(&extra, &action);

        let mut snowball_targets = Vec::new();
        if kind.is_indexable() {
            snowball_targets.extend(extract_snowball_targets(&about));
            let desc_sel = Selector::parse(".tgme_page_description").unwrap();
            let link_sel = Selector::parse("a[href]").unwrap();
            if let Some(desc) = dom.select(&desc_sel).next() {
                snowball_targets.extend(link_targets(desc, &link_sel, username));
            }
        }
        let (members, online) = parse_member_line(&extra);
        let mut out = WebMirrorCrawlOutput {
            kind,
            primary_username: None,
            peer: TgPeer {
                id: deterministic_peer_id(username),
                username: Some(username.to_string()),
                invite_hash: None,
                peer_type: if kind == AccountKind::Group { "group" } else { "channel" }.to_string(),
                title,
                about,
                member_count: members,
                online_count: online,
                avg_views: 0.0,
                active_posters_ratio: 0.0,
                tgcred_score: 0.20,
                impersonation_risk: false,
                is_nsfw: false,
                simhash: 0,
                status: PEER_STATUS_INDEXED.to_string(),
                tier: "E".to_string(),
                tier_since: Some(chrono::Utc::now()),
                quality_score: 0.5,
                resident_account_id: None,
                last_crawled_msg_id: 0,
                last_message_at: None,
                updated_at: Utc::now(),
            },
            documents: Vec::new(),
            forward_usernames: Vec::new(),
            snowball_targets,
            history_complete: false,
        };
        finalize(&mut out);
        Ok(out)
    }
}

/// Either a channel card (what the `t.me/s/<name>` feed header says about the chat) or a
/// completely absent preview, which the caller reports as a not-found error.
fn parse_channel_card(
    dom: &Html,
    sels: &MirrorSelectors,
) -> Result<Option<ChannelCard>> {
    let Some(title_el) = dom.select(&sels.title).next() else {
        return Ok(None);
    };
    let title = title_el.text().collect::<Vec<_>>().join(" ").trim().to_string();
    let about = dom
        .select(&sels.desc)
        .next()
        .map(|e| e.text().collect::<Vec<_>>().join(" ").trim().to_string())
        .unwrap_or_default();

    let member_count = dom
        .select(&sels.counter)
        .next()
        .map(|e| parse_human_counter(&e.text().collect::<Vec<_>>().join("")))
        .unwrap_or(0);

    Ok(Some(ChannelCard {
        title,
        about,
        member_count,
    }))
}

/// Turns one `.tgme_widget_message` into its indexed document, collecting the links,
/// forward origins, highest message id and primary username it contributes into `acc`.
/// Returns `None` when the message carries no usable id (no `data-post="<name>/<id>"`).
fn parse_message(
    username: &str,
    peer_title: &str,
    peer_id: i64,
    msg_el: ElementRef<'_>,
    sels: &MirrorSelectors,
    acc: &mut MirrorAccumulator,
) -> Option<IndexedDocument> {
    let msg_id = record_message_id(msg_el, acc)?;
    let (body, link_and_fwd_targets) = collect_message_links(username, msg_el, sels, acc);
    acc.snowball_targets.extend(link_and_fwd_targets);

    let details = parse_message_details(msg_el, sels);
    let doc_kind = message_doc_kind(msg_el, sels, &details);

    Some(indexed_message(
        MessageContext {
            username,
            peer_title,
            peer_id,
            msg_id,
        },
        body,
        details,
        doc_kind,
    ))
}

/// `data-post` bookkeeping: parses the message id, bumps the page's highest id and
/// remembers the primary username. `None` when the message carries no usable id.
fn record_message_id(msg_el: ElementRef<'_>, acc: &mut MirrorAccumulator) -> Option<i64> {
    let data_post = msg_el.value().attr("data-post").unwrap_or_default();
    let msg_id: i64 = data_post
        .split('/')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if msg_id <= 0 {
        return None;
    }
    acc.max_msg_id = acc.max_msg_id.max(msg_id as i32);
    if acc.post_username.is_none() {
        acc.post_username = data_post
            .split('/')
            .next()
            .filter(|u| !u.is_empty())
            .map(|u| u.to_ascii_lowercase());
    }
    Some(msg_id)
}

/// Message text plus every link it contributes: the body's own links first, then the
/// `href` targets, then the forwarded-from channel (in that order). The forwarded-from
/// channel is also appended to `acc.forward_usernames`, for TGCred graph edges.
fn collect_message_links(
    username: &str,
    msg_el: ElementRef<'_>,
    sels: &MirrorSelectors,
    acc: &mut MirrorAccumulator,
) -> (String, Vec<SnowballTarget>) {
    let body = msg_el
        .select(&sels.text)
        .next()
        .map(|t| t.text().collect::<Vec<_>>().join(" ").trim().to_string())
        .unwrap_or_default();

    let mut targets = extract_snowball_targets(&body);
    // Most promotion posts hide the target behind anchor text ("点击加入") or an
    // inline button, so the href attributes carry far more links than the text.
    targets.extend(link_targets(msg_el, &sels.link, username));

    // Track forwarded-from channel for TGCred graph edges!
    if let Some(fwd_el) = msg_el.select(&sels.fwd).next()
        && let Some(href) = fwd_el.value().attr("href")
        && let Some(SnowballTarget::PublicUsername(fwd_uname)) = SnowballTarget::parse_single(href)
        && fwd_uname != username
    {
        acc.forward_usernames.push(fwd_uname.clone());
        targets.push(SnowballTarget::PublicUsername(fwd_uname));
    }
    (body, targets)
}

/// Views, publish time and media facts read off one message element.
struct MessageDetails {
    views: i32,
    published_at: DateTime<Utc>,
    duration_secs: Option<u32>,
    has_video: bool,
    doc_file_name: Option<String>,
    doc_size_bytes: Option<u64>,
}

fn parse_message_details(msg_el: ElementRef<'_>, sels: &MirrorSelectors) -> MessageDetails {
    let views = msg_el
        .select(&sels.views)
        .next()
        .map(|v| parse_human_counter(&v.text().collect::<Vec<_>>().join("")))
        .unwrap_or(0);

    let published_at = msg_el
        .select(&sels.time)
        .next()
        .and_then(|t| t.value().attr("datetime"))
        .and_then(|dt| DateTime::parse_from_rfc3339(dt).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);

    let duration_secs = msg_el
        .select(&sels.duration)
        .next()
        .and_then(|d| parse_duration_str(&d.text().collect::<Vec<_>>().join("")));
    let has_video = duration_secs.is_some() || msg_el.select(&sels.video_wrap).next().is_some();

    let doc_file_name = msg_el
        .select(&sels.doc_title)
        .next()
        .map(|d| d.text().collect::<Vec<_>>().join(" ").trim().to_string());
    let doc_size_bytes = msg_el
        .select(&sels.doc_extra)
        .next()
        .and_then(|d| parse_human_bytes(&d.text().collect::<Vec<_>>().join("")));

    MessageDetails {
        views,
        published_at,
        duration_secs,
        has_video,
        doc_file_name,
        doc_size_bytes,
    }
}

/// Photo and voice posts were filed as plain text, which made picture- and
/// voice-based channels look like they post nothing but short notes.
fn message_doc_kind(
    msg_el: ElementRef<'_>,
    sels: &MirrorSelectors,
    details: &MessageDetails,
) -> DocKind {
    if details.has_video {
        DocKind::Video
    } else if details.doc_file_name.is_some() {
        DocKind::File
    } else if msg_el.select(&sels.voice).next().is_some() {
        DocKind::Audio
    } else if msg_el.select(&sels.photo).next().is_some() {
        DocKind::Photo
    } else {
        DocKind::Post
    }
}

/// Where a message lives, as the parsers above resolved it.
struct MessageContext<'a> {
    username: &'a str,
    peer_title: &'a str,
    peer_id: i64,
    msg_id: i64,
}

/// Assembles the indexed document out of the parsed stages.
fn indexed_message(
    ctx: MessageContext<'_>,
    body: String,
    details: MessageDetails,
    doc_kind: DocKind,
) -> IndexedDocument {
    let MessageContext {
        username,
        peer_title,
        peer_id,
        msg_id,
    } = ctx;
    let MessageDetails {
        views,
        published_at,
        duration_secs,
        has_video,
        doc_file_name,
        doc_size_bytes,
    } = details;

    let title = doc_file_name
        .clone()
        .unwrap_or_else(|| first_line_summary(&body, peer_title));

    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{msg_id}"),
        doc_kind,
        peer_id,
        peer_username: Some(username.to_string()),
        peer_title: peer_title.to_string(),
        message_id: Some(msg_id),
        url: format!("https://t.me/{username}/{msg_id}"),
        title,
        body,
        media_codes: Vec::new(),
        media_meta: MediaMeta {
            duration_secs,
            file_size_bytes: doc_size_bytes,
            file_name: doc_file_name,
            has_direct_media: has_video || doc_size_bytes.is_some(),
            ..Default::default()
        },
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: String::new(),
        status: PEER_STATUS_INDEXED.to_string(),
        gate_reason: String::new(),
        views,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at,
        indexed_at: Utc::now(),
    }
}

/// The chat header of a `t.me/s/<name>` page: title, "about" text and member count.
struct ChannelCard {
    title: String,
    about: String,
    member_count: i32,
}

/// Everything `parse_mirror_html` collects while walking the message feed.
#[derive(Default)]
struct MirrorAccumulator {
    documents: Vec<IndexedDocument>,
    forward_usernames: Vec<String>,
    snowball_targets: Vec<SnowballTarget>,
    max_msg_id: i32,
    /// Primary username seen in the first usable `data-post="<name>/<id>"`.
    post_username: Option<String>,
}

/// Selectors the web-mirror parsers share, compiled once per page instead of once per message.
struct MirrorSelectors {
    title: Selector,
    desc: Selector,
    counter: Selector,
    msg: Selector,
    text: Selector,
    views: Selector,
    duration: Selector,
    video_wrap: Selector,
    doc_title: Selector,
    doc_extra: Selector,
    photo: Selector,
    voice: Selector,
    fwd: Selector,
    time: Selector,
    link: Selector,
    channel_info: Selector,
}

fn mirror_selectors() -> MirrorSelectors {
    MirrorSelectors {
        title: Selector::parse(".tgme_channel_info_header_title, .tgme_page_title").unwrap(),
        desc: Selector::parse(".tgme_channel_info_description, .tgme_page_description").unwrap(),
        counter: Selector::parse(".tgme_channel_info_counter .counter_value, .tgme_page_extra").unwrap(),
        msg: Selector::parse(".tgme_widget_message").unwrap(),
        text: Selector::parse(".tgme_widget_message_text").unwrap(),
        views: Selector::parse(".tgme_widget_message_views").unwrap(),
        duration: Selector::parse(".tgme_widget_message_video_duration, time.message_video_duration").unwrap(),
        video_wrap: Selector::parse(".tgme_widget_message_video_player, video").unwrap(),
        doc_title: Selector::parse(".tgme_widget_message_document_title").unwrap(),
        doc_extra: Selector::parse(".tgme_widget_message_document_extra").unwrap(),
        photo: Selector::parse(".tgme_widget_message_photo_wrap").unwrap(),
        voice: Selector::parse(".tgme_widget_message_voice, .tgme_widget_message_voice_player, .tgme_widget_message_roundvideo_player").unwrap(),
        fwd: Selector::parse("a.tgme_widget_message_forwarded_from_name").unwrap(),
        time: Selector::parse("a.tgme_widget_message_date time").unwrap(),
        link: Selector::parse("a[href]").unwrap(),
        channel_info: Selector::parse(".tgme_channel_info").unwrap(),
    }
}

/// Classifies a `t.me/<name>` card from its subtitle ("17 212 members, 71 online",
/// "12.3K subscribers", "@handle") and action button ("Start Bot", "Send Message").
fn classify_profile(extra: &str, action: &str) -> AccountKind {
    let extra_l = extra.to_ascii_lowercase();
    let action_l = action.to_ascii_lowercase();
    if extra_l.contains("member") {
        AccountKind::Group
    } else if extra_l.contains("subscriber") {
        AccountKind::Channel
    } else if action_l.contains("bot") {
        AccountKind::Bot
    } else {
        AccountKind::User
    }
}

/// Snowball targets from every link inside `root`, minus links back to `self_username`.
fn link_targets(root: ElementRef<'_>, link_sel: &Selector, self_username: &str) -> Vec<SnowballTarget> {
    let mut out = Vec::new();
    for a in root.select(link_sel) {
        let Some(href) = a.value().attr("href") else { continue };
        if let Some(domain) = href
            .strip_prefix("tg://resolve?domain=")
            .map(|d| d.split('&').next().unwrap_or(d))
        {
            if let Some(t) = SnowballTarget::parse_single(domain) {
                out.push(t);
            }
            continue;
        }
        out.extend(extract_snowball_targets(href));
    }
    out.retain(|t| !matches!(t, SnowballTarget::PublicUsername(u) if u == self_username));
    out
}

fn oldest_message_id(docs: &[IndexedDocument]) -> i64 {
    docs.iter().filter_map(|d| d.message_id).min().unwrap_or(0)
}

/// 历史翻页条件：stop_at=0 表示完整补历史（full）；否则停止在已索引最新消息之前。
fn can_page_history(current_len: usize, max_messages: usize, oldest: i64, stop_at_msg_id: i64) -> bool {
    current_len < max_messages && oldest > stop_at_msg_id.max(1)
}

/// Recomputes aggregate peer fields over all collected pages and dedupes link lists.
fn finalize(out: &mut WebMirrorCrawlOutput) {
    if !out.documents.is_empty() {
        out.peer.avg_views =
            out.documents.iter().map(|d| d.views.max(0) as f64).sum::<f64>() / out.documents.len() as f64;
        out.peer.last_message_at = out.documents.iter().map(|d| d.published_at).max();
        out.peer.last_crawled_msg_id = out
            .documents
            .iter()
            .filter_map(|d| d.message_id)
            .max()
            .unwrap_or(0)
            .min(i32::MAX as i64) as i32;
    }
    let mut seen = HashSet::new();
    out.snowball_targets.retain(|t| seen.insert(t.clone()));
    let mut seen_fwd = HashSet::new();
    out.forward_usernames.retain(|u| seen_fwd.insert(u.clone()));
}

// 主体规范 ID 的单一实现位于 sousou-core::peer_identity；这里保留原路径导出供采集侧与既有调用使用。
pub use sousou_core::peer_identity::deterministic_peer_id;

fn first_line_summary(body: &str, fallback: &str) -> String {
    let line = body.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        fallback.to_string()
    } else {
        line.chars().take(90).collect()
    }
}

/// Parses Telegram's human counters: "26.3K", "1.2M subscribers", "17 212 members",
/// "3,481". A K/M suffix only counts when it stands alone, so the "M" of "members" is
/// not read as "million".
fn parse_human_counter(raw: &str) -> i32 {
    let s = raw.trim().replace(['\u{a0}', '\u{202f}', '\u{2009}'], " ");
    let mut chars = s.chars().peekable();
    let mut number = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() || c == '.' || ((c == ' ' || c == ',') && !number.is_empty()) {
            number.push(c);
            chars.next();
        } else {
            break;
        }
    }
    // A space may separate thousands ("17 212") or end the number ("26.3K members");
    // either way it is not part of the value.
    let digits: String = number.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    let Ok(val) = digits.parse::<f64>() else {
        return 0;
    };
    let suffix = chars.next().map(|c| c.to_ascii_uppercase());
    let standalone = chars.peek().map(|c| !c.is_ascii_alphabetic()).unwrap_or(true);
    let scaled = match (suffix, standalone) {
        (Some('K'), true) => val * 1_000.0,
        (Some('M'), true) => val * 1_000_000.0,
        (Some('B'), true) => val * 1_000_000_000.0,
        _ => val,
    };
    scaled.min(i32::MAX as f64) as i32
}

/// "17 212 members, 71 online" -> (17212, 71); "12.3K subscribers" -> (12300, 0).
fn parse_member_line(extra: &str) -> (i32, i32) {
    let mut parts = extra.split(',');
    let first = parts.next().map(parse_human_counter).unwrap_or(0);
    let online = parts
        .find(|p| p.to_ascii_lowercase().contains("online"))
        .map(parse_human_counter)
        .unwrap_or(0);
    (first, online)
}

fn parse_duration_str(raw: &str) -> Option<u32> {
    let parts: Vec<u32> = raw
        .trim()
        .split(':')
        .filter_map(|p| p.trim().parse::<u32>().ok())
        .collect();
    match parts.as_slice() {
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

fn parse_human_bytes(raw: &str) -> Option<u64> {
    let upper = raw.to_ascii_uppercase();
    let num_str: String = upper
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let val = num_str.parse::<f64>().ok()?;
    if upper.contains("GB") {
        Some((val * 1024.0 * 1024.0 * 1024.0) as u64)
    } else if upper.contains("MB") {
        Some((val * 1024.0 * 1024.0) as u64)
    } else if upper.contains("KB") {
        Some((val * 1024.0) as u64)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_and_voice_posts_get_their_own_kinds() {
        let html = r#"
        <html><body>
          <div class="tgme_channel_info"><div class="tgme_channel_info_header_title">语音包</div>
            <div class="tgme_channel_info_counter"><span class="counter_value">27.3K</span></div></div>
          <div class="tgme_widget_message" data-post="voice_chan/1">
            <div class="tgme_widget_message_voice_player"><audio class="tgme_widget_message_voice"></audio></div>
            <span class="tgme_widget_message_views">1.9K</span>
          </div>
          <div class="tgme_widget_message" data-post="voice_chan/2">
            <a class="tgme_widget_message_photo_wrap" style="background-image:url('x.jpg')"></a>
            <div class="tgme_widget_message_text">新图</div>
            <span class="tgme_widget_message_views">2K</span>
          </div>
          <div class="tgme_widget_message" data-post="voice_chan/3">
            <div class="tgme_widget_message_text">今天的更新说明，下周继续</div>
            <span class="tgme_widget_message_views">1K</span>
          </div>
        </body></html>
        "#;
        let out = WebMirrorScraper::parse_mirror_html("voice_chan", html, 50).unwrap();
        let kinds: Vec<DocKind> = out.documents.iter().map(|d| d.doc_kind).collect();
        assert_eq!(kinds, vec![DocKind::Audio, DocKind::Photo, DocKind::Post]);
    }

    #[test]
    fn test_parse_tme_mirror_html_extracts_video_duration_and_forwards() {
        let sample_html = r#"
        <html><body>
          <div class="tgme_channel_info">
            <div class="tgme_channel_info_header_title">测试资源频道</div>
            <div class="tgme_channel_info_description">官方合作导航 @partner_hub</div>
            <div class="tgme_channel_info_counter"><span class="counter_value">42.5K</span></div>
          </div>
          <div class="tgme_widget_message" data-post="demo_chan/108">
            <a class="tgme_widget_message_forwarded_from_name" href="https://t.me/origin_master">Origin</a>
            <div class="tgme_widget_message_video_player">
              <time class="tgme_widget_message_video_duration">01:35:20</time>
            </div>
            <div class="tgme_widget_message_text">SSNI-888 完整高清中文字幕直出 https://t.me/+AbCdEfGhIj12345</div>
            <span class="tgme_widget_message_views">18.4K</span>
          </div>
        </body></html>
        "#;

        let out = WebMirrorScraper::parse_mirror_html("demo_chan", sample_html, 50).unwrap();
        assert_eq!(out.peer.member_count, 42_500);
        assert_eq!(out.documents.len(), 1);
        assert_eq!(out.documents[0].doc_kind, DocKind::Video);
        assert_eq!(out.documents[0].media_meta.duration_secs, Some(5720));
        assert_eq!(out.documents[0].views, 18_400);
        assert_eq!(out.forward_usernames, vec!["origin_master".to_string()]);
        assert!(out.snowball_targets.len() >= 2);
        assert_eq!(out.kind, AccountKind::Channel);
    }

    #[test]
    fn counters_do_not_read_the_m_of_members_as_million() {
        assert_eq!(parse_human_counter("26.3K"), 26_300);
        assert_eq!(parse_human_counter("1.2M subscribers"), 1_200_000);
        assert_eq!(parse_human_counter("17 212 members, 71 online"), 17_212);
        assert_eq!(parse_human_counter("17\u{a0}212 members"), 17_212);
        assert_eq!(parse_human_counter("3,481"), 3_481);
        assert_eq!(parse_human_counter("18.4K"), 18_400);
        assert_eq!(parse_human_counter("@someone"), 0);
        assert_eq!(parse_member_line("17 212 members, 71 online"), (17_212, 71));
    }

    fn card(extra: &str, action: &str) -> String {
        format!(
            r#"<html><body><div class="tgme_page">
              <div class="tgme_page_title"><span dir="auto">Card Title</span></div>
              <div class="tgme_page_extra">{extra}</div>
              <div class="tgme_page_description">入口 <a href="https://t.me/next_hop_chan">点这里</a></div>
              <a class="tgme_action_button_new" href="tg://resolve?domain=x">{action}</a>
            </div></body></html>"#
        )
    }

    #[test]
    fn classifies_profile_cards() {
        let group = WebMirrorScraper::parse_mirror_html("some_group", &card("17 212 members, 71 online", "View in Telegram"), 50).unwrap();
        assert_eq!(group.kind, AccountKind::Group);
        assert_eq!((group.peer.member_count, group.peer.online_count), (17_212, 71));
        assert_eq!(group.peer.peer_type, "group");
        assert!(group.snowball_targets.contains(&SnowballTarget::PublicUsername("next_hop_chan".into())));

        let bot = WebMirrorScraper::parse_mirror_html("some_xbot", &card("@some_xbot", "Start Bot"), 50).unwrap();
        assert_eq!(bot.kind, AccountKind::Bot);
        assert!(bot.snowball_targets.is_empty(), "dead ends are not expanded");

        let user = WebMirrorScraper::parse_mirror_html("someone", &card("@someone", "Send Message"), 50).unwrap();
        assert_eq!(user.kind, AccountKind::User);

        let quiet = WebMirrorScraper::parse_mirror_html("quiet_chan", &card("12.3K subscribers", "View in Telegram"), 50).unwrap();
        assert_eq!((quiet.kind, quiet.peer.member_count), (AccountKind::Channel, 12_300));
    }

    #[test]
    fn extracts_links_hidden_behind_anchor_text_and_buttons() {
        let html = r#"<html><body>
          <div class="tgme_channel_info"><div class="tgme_channel_info_header_title">互推导航</div></div>
          <div class="tgme_widget_message" data-post="hub_chan/9">
            <div class="tgme_widget_message_text">今日推荐：<a href="https://t.me/Hidden_Chan">点击加入</a>
              <a href="https://t.me/+AbCdEfGhIj12345">私密群</a> <a href="https://t.me/hub_chan/3">往期</a></div>
            <div class="tgme_widget_message_inline_keyboard">
              <a class="tgme_widget_message_inline_button" href="https://t.me/button_chan">进入频道</a>
              <a class="tgme_widget_message_inline_button" href="tg://resolve?domain=deep_link_chan&start=1">打开</a>
            </div>
          </div>
        </body></html>"#;
        let out = WebMirrorScraper::parse_mirror_html("hub_chan", html, 50).unwrap();
        let has = |u: &str| out.snowball_targets.contains(&SnowballTarget::PublicUsername(u.into()));
        assert!(has("hidden_chan") && has("button_chan") && has("deep_link_chan"), "{:?}", out.snowball_targets);
        assert!(out.snowball_targets.contains(&SnowballTarget::PrivateInviteHash("AbCdEfGhIj12345".into())));
        assert!(!has("hub_chan"), "links back to the channel itself are dropped");
        assert_eq!(out.primary_username, None);

        let alias = WebMirrorScraper::parse_mirror_html("hub_alias", html, 50).unwrap();
        assert_eq!(alias.primary_username.as_deref(), Some("hub_chan"), "secondary username detected");
    }

    #[test]
    fn full_history_stage_does_not_stop_at_the_newest_indexed_id() {
        // 浅采之后刷新：首屏最旧 80 <= 已索引最新 100，不应继续向后翻。
        assert!(!can_page_history(20, 300, 80, 100));
        // 全量补历史：stop_at=0 必须继续翻页，直到达到上限或历史末尾。
        assert!(can_page_history(20, 300, 80, 0));
        assert!(!can_page_history(300, 300, 80, 0));
    }

    fn channel_messages_html(ids: impl Iterator<Item = i64>) -> String {
        let mut html = String::from(
            r#"<html><body><div class="tgme_channel_info"><div class="tgme_channel_info_header_title">Gap Channel</div></div>"#,
        );
        for id in ids {
            html.push_str(&format!(
                r#"<div class="tgme_widget_message" data-post="gap_chan/{id}"><div class="tgme_widget_message_text">Normal channel message {id} for bounded backfill verification</div></div>"#
            ));
        }
        html.push_str("</body></html>");
        html
    }

    #[tokio::test]
    async fn backfill_fetches_explicit_before_window_with_budget() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let _ = tx.send(String::from_utf8_lossy(&buf[..n]).to_string());
            let html = channel_messages_html((116..=120).rev());
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let scraper = WebMirrorScraper::with_base_url(format!("http://{addr}"), 50);
        let seed_html = channel_messages_html((121..=125).rev());
        let seed = WebMirrorScraper::parse_mirror_html("gap_chan", &seed_html, 50).unwrap();
        let gap = detect_message_gap(100, &[121, 122, 123, 124, 125]).expect("gap detected");
        assert_eq!(gap, CrawlGap { low: 101, high: 120 });

        let page = scraper
            .crawl_backfill("gap_chan", &seed, gap.high + 1, gap.low, 5)
            .await
            .unwrap();
        let request = rx.await.unwrap();
        assert!(request.starts_with("GET /s/gap_chan?before=121 "), "{request}");
        let ids: Vec<i64> = page.documents.iter().filter_map(|d| d.message_id).collect();
        assert_eq!(ids.len(), 5, "budget caps the slice");
        assert_eq!((*ids.iter().min().unwrap(), *ids.iter().max().unwrap()), (116, 120));
        assert!(!page.history_complete, "bounded slice did not reach low bound");
        assert_eq!(
            advance_crawl_gap(gap, &ids),
            Some(CrawlGap { low: 101, high: 115 }),
            "remaining lower part stays pending for next refresh"
        );
    }
}
