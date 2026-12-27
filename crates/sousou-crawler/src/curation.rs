//! Crawl curation: decides whether a discovered channel/group belongs in the index and
//! whether its outbound links are worth following.
//!
//! Link discovery alone drifts: one crypto channel links to wallets, which link to
//! Russian and Uzbek communities, which link to casinos. A focused crawler only indexes
//! *and expands* nodes that pass these gates, so off-topic regions never get explored.
//!
//! Stage 1 is deterministic and cheap (language, gambling, fraud, CSAM sentinel).
//! Stage 2 is an optional LLM review (`ai_review`) for whatever stage 1 lets through.

use regex::Regex;
use sousou_algo::{keywords, SafetySentinel};
use std::sync::LazyLock;

/// Phone numbers and messenger ids in a description: "电话微信 19870051683", "vx: abc_123".
/// Only these mark a business card; a bare @admin handle is common in ordinary groups.
static CONTACT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\+?\d[\d\s-]{7,16}\d|(?:微信|薇信|威信|v信|vx|wx|wechat|qq|扣扣)\s*[:：号]?\s*[a-z0-9_-]{5,})").unwrap()
});
/// Handles and links, removed (with the contacts) before measuring what else is said.
static HANDLE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(@[a-z][a-z0-9_]{3,31}|https?://\S+|t\.me/\S+)").unwrap());
/// Words around a contact that carry no content of their own.
const CONTACT_WORDS: &[&str] = &["电话", "手机", "微信", "薇信", "威信", "联系", "联系方式", "客服", "咨询", "预约", "加", "私聊", "飞机", "号码", "qq", "vx", "wx", "tg", "telegram"];

/// A chat with no posts whose description is only a way to contact someone (a phone
/// number, a WeChat id ...): a business card for an ad, nothing to search.
pub fn is_contact_only_ad(about: &str, has_posts: bool) -> bool {
    if has_posts || !CONTACT_RE.is_match(about) {
        return false;
    }
    let stripped = CONTACT_RE.replace_all(about, " ");
    let mut rest = HANDLE_RE.replace_all(&stripped, " ").to_lowercase();
    for w in CONTACT_WORDS {
        rest = rest.replace(w, " ");
    }
    rest.chars().filter(|c| c.is_alphanumeric()).count() <= 12
}

/// Up to this many message texts are sampled for review.
pub const SAMPLE_MESSAGES: usize = 8;

/// What a reviewer sees about a peer.
#[derive(Debug, Clone, Default)]
pub struct PeerSample {
    pub username: String,
    pub title: String,
    pub about: String,
    pub member_count: i32,
    pub is_group: bool,
    pub messages: Vec<String>,
}

impl PeerSample {
    fn all_text(&self) -> String {
        let mut s = format!("{}\n{}", self.title, self.about);
        for m in &self.messages {
            s.push('\n');
            s.push_str(m);
        }
        s
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    OffLanguage,
    Gambling,
    Fraud,
    Csam,
    /// The LLM reviewer rejected it for another policy reason.
    Policy,
    /// Discovered automatically but too small to be worth indexing.
    TooSmall,
    /// SEO / traffic "directory" group from a link-farm network.
    SpamDirectory,
    /// Another public username of a chat already indexed under its main handle.
    Duplicate,
    /// No posts, and a description that is only a phone number / messenger id.
    PureAd,
    /// No posts, and a description that is a list of search-bait keywords.
    KeywordStuffing,
    /// Both AI reviewers independently labelled it gambling / fraud / other illegal.
    /// Taken offline but not blacklisted: one click in the admin restores it.
    AiGambling,
    AiFraud,
    AiIllegal,
}

impl RejectReason {
    pub fn code(self) -> &'static str {
        match self {
            RejectReason::OffLanguage => "off_language",
            RejectReason::Gambling => "gambling",
            RejectReason::Fraud => "fraud",
            RejectReason::Csam => "csam",
            RejectReason::Policy => "policy",
            RejectReason::TooSmall => "too_small",
            RejectReason::SpamDirectory => "spam_directory",
            RejectReason::Duplicate => "duplicate",
            RejectReason::PureAd => "pure_ad",
            RejectReason::KeywordStuffing => "keyword_stuffing",
            RejectReason::AiGambling => "ai_gambling",
            RejectReason::AiFraud => "ai_fraud",
            RejectReason::AiIllegal => "ai_illegal",
        }
    }

    /// Harmful categories are blacklisted (kept out for good); off-topic ones are only retired.
    pub fn is_harmful(self) -> bool {
        !matches!(
            self,
            RejectReason::OffLanguage
                | RejectReason::TooSmall
                | RejectReason::SpamDirectory
                | RejectReason::Duplicate
                | RejectReason::PureAd
                | RejectReason::KeywordStuffing
                | RejectReason::AiGambling
                | RejectReason::AiFraud
                | RejectReason::AiIllegal
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Index it and follow its links.
    Accept,
    Reject(RejectReason, String),
    /// Hold for a human: indexed but hidden from search, links not followed.
    Review(String),
}

/// Which audience the index serves. `Chinese` keeps channels whose text is mostly CJK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageScope {
    Chinese,
    Any,
}

impl LanguageScope {
    pub fn from_env_value(v: &str) -> Self {
        match v.trim().to_ascii_lowercase().as_str() {
            "any" | "all" | "*" | "" => LanguageScope::Any,
            _ => LanguageScope::Chinese,
        }
    }
}

// 内容风险评分统一由 `sousou_algo::keywords` 提供；这里保留 re-export 供审核后台与既有调用。
pub use sousou_algo::keywords::{
    fraud_hits, gambling_score, is_harmful_ad, FRAUD_THRESHOLD, GAMBLING_THRESHOLD,
};

/// Directory-style names are only treated as link farms below this size.
pub const SPAM_DIRECTORY_MAX_MEMBERS: i32 = 2000;

/// Strips URLs and @handles so link-heavy Chinese posts are not mistaken for English.
fn strip_links(text: &str) -> String {
    text.split_whitespace()
        .filter(|w| !(w.starts_with("http://") || w.starts_with("https://") || w.starts_with('@') || w.contains("t.me/")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Share of CJK characters (Han + Japanese kana) among all letters, 0.0..=1.0.
pub fn cjk_ratio(text: &str) -> f64 {
    let cleaned = strip_links(text);
    let (mut cjk, mut other) = (0usize, 0usize);
    for c in cleaned.chars() {
        let cp = c as u32;
        let is_cjk = (0x4E00..=0x9FFF).contains(&cp)
            || (0x3400..=0x4DBF).contains(&cp)
            || (0x3040..=0x30FF).contains(&cp)
            || (0xF900..=0xFAFF).contains(&cp);
        if is_cjk {
            cjk += 1;
        } else if c.is_alphabetic() {
            other += 1;
        }
    }
    if cjk + other == 0 {
        return 0.0;
    }
    cjk as f64 / (cjk + other) as f64
}

/// 一条规则门禁检查的实测值与阈值（与结论同一次计算产出，随结论落库）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct RuleCheck {
    /// 稳定键（前端可据此组织结构）
    pub key: &'static str,
    /// 中文名
    pub label: &'static str,
    /// 实测值，如 "6 分 · 4/6 帖"
    pub value: String,
    /// 触发阈值（人读）
    pub threshold: &'static str,
    /// 是否命中（该门禁被触发）。硬性拒绝按顺序短路；转人工类线索最后才定论。
    pub hit: bool,
}

/// 规则门禁的完整产出：结论 + 逐项打分依据（按评估顺序，命中即停）。
#[derive(Debug, Clone)]
pub struct RuleGate {
    pub verdict: Verdict,
    pub checks: Vec<RuleCheck>,
}

fn rule_check(key: &'static str, label: &'static str, value: String, threshold: &'static str, hit: bool) -> RuleCheck {
    RuleCheck { key, label, value, threshold, hit }
}

/// 一道规则门禁的产出：该门禁的实测记录，以及命中时的结论（未命中为 `None`）。
/// `rule_gate` 负责按评估顺序把记录 append 进证据列表，并在有结论时立即短路返回。
struct GateStep {
    check: RuleCheck,
    verdict: Option<Verdict>,
}

impl GateStep {
    fn pass(check: RuleCheck) -> Self {
        GateStep { check, verdict: None }
    }

    fn fired(check: RuleCheck, verdict: Verdict) -> Self {
        GateStep { check, verdict: Some(verdict) }
    }
}

/// 逐帖跑一遍未成年红线检查：返回首条硬拦截原因（命中即停）、命中的帖数，
/// 以及首条仅“未成年线索”的命中原因（留到最后转人工）。
fn scan_posts_csam(messages: &[String]) -> (Option<String>, usize, Option<String>) {
    let mut message_hit: Option<String> = None;
    let mut hit_posts = 0usize;
    let mut hard_hit: Option<String> = None;
    for m in messages {
        if let Err(e) = SafetySentinel::check_text(m) {
            let why = e.to_string();
            hit_posts += 1;
            if why.contains("zero-tolerance") {
                hard_hit = Some(why);
                break;
            }
            message_hit.get_or_insert(why);
        }
    }
    (hard_hit, hit_posts, message_hit)
}

/// 门禁 1：频道名片（名称/简介）涉未成年即拒。
fn gate_csam_card(card: &str) -> GateStep {
    // The channel itself is about it: reject.
    if let Err(e) = SafetySentinel::check_text(card) {
        let why = e.to_string();
        let check = rule_check("csam_card", "涉未成年（名称/简介）", format!("命中：{why}"), "红线词即拒绝", true);
        let verdict = Verdict::Reject(RejectReason::Csam, why);
        return GateStep::fired(check, verdict);
    }
    GateStep::pass(rule_check("csam_card", "涉未成年（名称/简介）", "未命中".into(), "红线词即拒绝", false))
}

/// 门禁 2：帖子里的硬拦截词即拒（仅“未成年线索”的最后转人工判定不在这一步）。
fn gate_csam_post(hard_hit: &Option<String>, hit_posts: usize, posts: usize, message_hit: &Option<String>) -> GateStep {
    if let Some(why) = hard_hit {
        let check = rule_check("csam_post", "涉未成年（帖子）", format!("命中：{why}"), "红线词即拒绝", true);
        let verdict = Verdict::Reject(RejectReason::Csam, why.clone());
        return GateStep::fired(check, verdict);
    }
    let csam_post_value = match message_hit {
        Some(why) => format!("{hit_posts}/{posts} 帖命中：{why}"),
        None => "未命中".to_string(),
    };
    GateStep::pass(rule_check(
        "csam_post",
        "涉未成年（帖子）",
        csam_post_value,
        "红线词即拒绝；未成年线索转人工",
        message_hit.is_some(),
    ))
}

/// 门禁 3：网赌推广。名片/名称的分数或“半数以上是赌帖”都算频道本身在推赌。
fn gate_gambling(card: &str, title: &str, messages: &[String], posts: usize) -> GateStep {
    // Gambling / fraud is a property of the channel when its own name or description says
    // so (casino brands hide behind innocuous posts, so the title counts twice), or when at
    // least half of its posts are such ads. A channel that merely carries some casino ads
    // (how many adult channels monetise) is kept; those posts are dropped one by one.
    let g = gambling_score(card) + gambling_score(title);
    let casino_posts = messages.iter().filter(|m| gambling_score(m) >= GAMBLING_THRESHOLD).count();
    let gambling_hit = g >= GAMBLING_THRESHOLD || (posts >= 3 && casino_posts * 2 >= posts);
    let check = rule_check(
        "gambling",
        "网赌推广",
        format!("{g} 分 · {casino_posts}/{posts} 帖"),
        "≥3 分 或 ≥半数帖",
        gambling_hit,
    );
    if !gambling_hit {
        return GateStep::pass(check);
    }
    let verdict = Verdict::Reject(
        RejectReason::Gambling,
        format!("casino promotion (name/description score {g}, {casino_posts}/{posts} posts)"),
    );
    GateStep::fired(check, verdict)
}

/// 门禁 4：诈骗 / 洗钱服务。
fn gate_fraud(card: &str, messages: &[String], posts: usize) -> GateStep {
    let f = fraud_hits(card);
    let fraud_posts = messages.iter().filter(|m| fraud_hits(m) >= FRAUD_THRESHOLD).count();
    let fraud_hit = f >= FRAUD_THRESHOLD || (posts >= 3 && fraud_posts * 2 >= posts);
    let check = rule_check(
        "fraud",
        "诈骗 / 洗钱",
        format!("{f} 词 · {fraud_posts}/{posts} 帖"),
        "≥2 词 或 ≥半数帖",
        fraud_hit,
    );
    if !fraud_hit {
        return GateStep::pass(check);
    }
    let verdict = Verdict::Reject(
        RejectReason::Fraud,
        format!("fraud / laundering services (name/description {f} terms, {fraud_posts}/{posts} posts)"),
    );
    GateStep::fired(check, verdict)
}

/// 门禁 5：名称里的灰产词（只看名称，简介里的推广位不算）。
fn gate_gray_industry(title: &str) -> GateStep {
    // Scam-compound hiring / gray-market groups name themselves for what they are. Only the
    // name counts: whole networks paste one cross-promotion block ("求职甩人 @x …") into
    // every description, and an ad in the description no more makes a channel 灰产 than a
    // casino ad makes a news channel a casino. Descriptions are left to the AI reviewers.
    let gray_term = keywords::find_term(&title.to_lowercase(), &keywords::current().gray_industry).map(str::to_string);
    let check = rule_check(
        "gray_industry",
        "灰产名称",
        gray_term.as_deref().map(|t| format!("命中：{t}")).unwrap_or_else(|| "未命中".into()),
        "名称含灰产词",
        gray_term.is_some(),
    );
    match gray_term {
        Some(term) => GateStep::fired(check, Verdict::Reject(RejectReason::Fraud, format!("gray-industry group (name: '{term}')"))),
        None => GateStep::pass(check),
    }
}

/// 门禁 6：名称/简介里的禁词。
fn gate_name_block(card: &str) -> GateStep {
    let name_block_term = keywords::find_term(&card.to_lowercase(), &keywords::current().name_block).map(str::to_string);
    let check = rule_check(
        "name_block",
        "名称禁词",
        name_block_term.as_deref().map(|t| format!("命中：{t}")).unwrap_or_else(|| "未命中".into()),
        "名称/简介命中禁词",
        name_block_term.is_some(),
    );
    match name_block_term {
        Some(term) => GateStep::fired(check, Verdict::Reject(RejectReason::Policy, format!("名称禁词：'{term}'"))),
        None => GateStep::pass(check),
    }
}

/// 门禁 7：频道无帖且简介只有联系方式（群聊看不到历史消息，跳过这道门禁）。
/// 返回 `None` 表示这道门禁不适用于该样本。
fn gate_pure_ad(sample: &PeerSample) -> Option<GateStep> {
    // Channels only: a group's chat is invisible to the web mirror, so "no posts" says
    // nothing about it and a contact line in its description is just housekeeping.
    if sample.is_group {
        return None;
    }
    let pure_ad = is_contact_only_ad(&sample.about, !sample.messages.is_empty());
    let check = rule_check(
        "pure_ad",
        "纯广告号",
        if pure_ad { "无帖子，简介只有联系方式".into() } else { "未命中".into() },
        "频道无帖且简介仅联系方式",
        pure_ad,
    );
    if !pure_ad {
        return Some(GateStep::pass(check));
    }
    let verdict = Verdict::Reject(RejectReason::PureAd, "没有任何帖子，简介只有联系方式".into());
    Some(GateStep::fired(check, verdict))
}

/// 门禁 8：频道无帖且简介是堆砌的搜索关键词（同样只对频道生效）。
fn gate_keyword_stuffing(sample: &PeerSample) -> Option<GateStep> {
    if sample.is_group || !sample.messages.is_empty() {
        return None;
    }
    let stuffed = sousou_algo::is_keyword_stuffed(&sample.about);
    let check = rule_check(
        "keyword_stuffing",
        "关键词堆砌",
        if stuffed { "无帖子，简介堆砌搜索词".into() } else { "未命中".into() },
        "频道无帖且简介堆砌关键词",
        stuffed,
    );
    if !stuffed {
        return Some(GateStep::pass(check));
    }
    let verdict = Verdict::Reject(RejectReason::KeywordStuffing, "没有任何帖子，简介是堆砌的搜索关键词".into());
    Some(GateStep::fired(check, verdict))
}

/// 门禁 9：中文占比（只在中文索引范围内检查）。
fn gate_language(sample: &PeerSample, scope: LanguageScope) -> Option<GateStep> {
    if scope != LanguageScope::Chinese {
        return None;
    }
    let ratio = cjk_ratio(&sample.all_text());
    let off_language = ratio < 0.3;
    let check = rule_check(
        "language",
        "中文占比",
        format!("{:.0}%", ratio * 100.0),
        "≥30%",
        off_language,
    );
    if !off_language {
        return Some(GateStep::pass(check));
    }
    let verdict = Verdict::Reject(RejectReason::OffLanguage, format!("not Chinese-language ({:.0}% CJK)", ratio * 100.0));
    Some(GateStep::fired(check, verdict))
}

/// 门禁 10：小号的“导航 / 搜索群”（链接农场）。
fn gate_spam_directory(sample: &PeerSample, card: &str) -> Option<GateStep> {
    // Link-farm "directory" groups: many tiny groups named 导航 / 搜索群 created to rank in
    // Telegram search and funnel traffic. Real directories are large, so size decides.
    if sample.member_count >= SPAM_DIRECTORY_MAX_MEMBERS {
        return None;
    }
    let k = keywords::current();
    let spam_term = keywords::find_term(&card.to_lowercase(), &k.spam_directory).map(str::to_string);
    let spam_hit = spam_term.is_some();
    let check = rule_check(
        "spam_directory",
        "导航刷量号",
        format!("{} 人 · {}", sample.member_count, spam_term.as_deref().map(|t| format!("命中：{t}")).unwrap_or_else(|| "未命中".into())),
        "＜2000 人且名称含导航词",
        spam_hit,
    );
    match spam_term {
        Some(term) => Some(GateStep::fired(
            check,
            Verdict::Reject(
                RejectReason::SpamDirectory,
                format!("directory-style name '{term}' with only {} members", sample.member_count),
            ),
        )),
        None => Some(GateStep::pass(check)),
    }
}

/// 门禁 11：年龄模糊措辞 + 性语境 → 转人工（不自动通过）。
fn gate_age_review(card: &str, messages: &[String]) -> GateStep {
    let age_hit = std::iter::once(card)
        .chain(messages.iter().map(String::as_str))
        .find_map(SafetySentinel::needs_age_review);
    let age_value = age_hit.as_ref().map(|(age, sexual)| format!("{age} + {sexual}")).unwrap_or_else(|| "未命中".into());
    let check = rule_check("age_review", "年龄模糊", age_value, "年龄模糊词 + 性语境 → 转人工", age_hit.is_some());
    if let Some((age, sexual)) = age_hit {
        return GateStep::fired(check, Verdict::Review(format!("age-ambiguous framing '{age}' with explicit '{sexual}'")));
    }
    GateStep::pass(check)
}

/// 把一道门禁的产物落到证据列表里；命中即带结论短路。
fn take_step(checks: &mut Vec<RuleCheck>, step: GateStep) -> Option<Verdict> {
    checks.push(step.check);
    step.verdict
}

/// Stage 1: deterministic gates.
///
/// Child-safety checks run on the channel card (title + description) and on each message
/// separately, never on everything concatenated: in a large adult channel a minor-coded
/// word in one post would otherwise pair with sexual words from unrelated posts.
///
/// Keeps every evaluated gate's measured value so the review drawer can show why the
/// verdict came out the way it did (the checks are evidence, not a second calculation).
pub fn rule_gate(sample: &PeerSample, scope: LanguageScope) -> RuleGate {
    let mut checks: Vec<RuleCheck> = Vec::new();
    let card = format!("{}\n{}", sample.title, sample.about);
    let posts = sample.messages.len();
    // 1. 名片涉未成年。
    if let Some(verdict) = take_step(&mut checks, gate_csam_card(&card)) {
        return RuleGate { verdict, checks };
    }
    // 2. 帖子涉未成年。硬拦截词即拒；只是“未成年线索”的留到最后转人工，
    //    这里先记下证据继续走更便宜的拒绝类门禁。
    let (hard_hit, hit_posts, message_hit) = scan_posts_csam(&sample.messages);
    if let Some(verdict) = take_step(&mut checks, gate_csam_post(&hard_hit, hit_posts, posts, &message_hit)) {
        return RuleGate { verdict, checks };
    }
    // 3–6. 频道自身的性质：网赌、诈骗、灰产名称、名称禁词。
    if let Some(verdict) = take_step(&mut checks, gate_gambling(&card, &sample.title, &sample.messages, posts)) {
        return RuleGate { verdict, checks };
    }
    if let Some(verdict) = take_step(&mut checks, gate_fraud(&card, &sample.messages, posts)) {
        return RuleGate { verdict, checks };
    }
    if let Some(verdict) = take_step(&mut checks, gate_gray_industry(&sample.title)) {
        return RuleGate { verdict, checks };
    }
    if let Some(verdict) = take_step(&mut checks, gate_name_block(&card)) {
        return RuleGate { verdict, checks };
    }
    // 7–8. 只有频道才有“没有帖子”这回事，群聊跳过这两道门禁（也就没有对应记录）。
    if let Some(step) = gate_pure_ad(sample)
        && let Some(verdict) = take_step(&mut checks, step)
    {
        return RuleGate { verdict, checks };
    }
    if let Some(step) = gate_keyword_stuffing(sample)
        && let Some(verdict) = take_step(&mut checks, step)
    {
        return RuleGate { verdict, checks };
    }
    // 9. 中文占比（只在中文范围内要求）。
    if let Some(step) = gate_language(sample, scope)
        && let Some(verdict) = take_step(&mut checks, step)
    {
        return RuleGate { verdict, checks };
    }
    // 10. 小号导航群 = 刷量链接农场。
    if let Some(step) = gate_spam_directory(sample, &card)
        && let Some(verdict) = take_step(&mut checks, step)
    {
        return RuleGate { verdict, checks };
    }
    // 便宜的拒绝类门禁都没命中，才轮到转人工的两条线索。
    if let Some(why) = message_hit {
        return RuleGate { verdict: Verdict::Review(format!("消息命中：{why}")), checks };
    }
    // 11. 年龄模糊措辞 + 性语境。
    if let Some(verdict) = take_step(&mut checks, gate_age_review(&card, &sample.messages)) {
        return RuleGate { verdict, checks };
    }
    RuleGate { verdict: Verdict::Accept, checks }
}

/// Verdict only: the common case for callers that do not record the evidence.
pub fn rule_verdict(sample: &PeerSample, scope: LanguageScope) -> Verdict {
    rule_gate(sample, scope).verdict
}

/// Whether two crawled peers are one chat reachable under several public usernames
/// (Telegram lets a group or channel hold more than one). Same kind, title and
/// description, and member counts that agree to within a few hours of joins and leaves.
/// Spam networks clone a title across many small chats, so tiny peers never match.
pub fn same_chat(a: &sousou_core::TgPeer, b: &sousou_core::TgPeer) -> bool {
    if a.id == b.id || a.peer_type != b.peer_type || a.title.trim() != b.title.trim() || a.about.trim() != b.about.trim() {
        return false;
    }
    let (x, y) = (a.member_count.max(0) as i64, b.member_count.max(0) as i64);
    let hi = x.max(y);
    hi >= 1000 && (x - y).abs() <= (hi / 200).max(3)
}

/// Which of a chat's usernames to keep (lower sorts first): the handle its own title or
/// description names, then the one with fewer digits, then the shorter one. Secondary
/// handles tend to be throwaway ones like `wsy9512`.
pub fn username_rank(p: &sousou_core::TgPeer) -> (bool, usize, usize, String) {
    let u = p.username.clone().unwrap_or_default().to_ascii_lowercase();
    let text = format!("{} {}", p.title, p.about).to_ascii_lowercase();
    let named = !u.is_empty() && text.contains(&format!("@{u}"));
    (!named, u.chars().filter(|c| c.is_ascii_digit()).count(), u.len(), u)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::PEER_STATUS_INDEXED;

    fn sample(title: &str, about: &str, msgs: &[&str]) -> PeerSample {
        PeerSample {
            username: "x".into(),
            title: title.into(),
            about: about.into(),
            messages: msgs.iter().map(|m| m.to_string()).collect(),
            // Realistic default; size-specific tests set their own.
            member_count: 5000,
            ..Default::default()
        }
    }

    fn chat(id: i64, uname: &str, title: &str, members: i32) -> sousou_core::TgPeer {
        sousou_core::TgPeer {
            id,
            username: Some(uname.into()),
            invite_hash: None,
            peer_type: "group".into(),
            title: title.into(),
            about: String::new(),
            member_count: members,
            online_count: 0,
            avg_views: 0.0,
            active_posters_ratio: 0.0,
            tgcred_score: 0.2,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: PEER_STATUS_INDEXED.into(),
            tier: "E".to_string(),
            tier_since: Some(chrono::Utc::now()),
            quality_score: 0.5,
            resident_account_id: None,
            last_crawled_msg_id: 0,
            last_message_at: None,
            updated_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn a_news_channel_running_casino_ads_keeps_its_news() {
        // Posts from a Southeast Asia news channel (@TX100): paid casino slots between
        // crime reporting. The ads are dropped; reporting *about* casinos is not an ad.
        let ads = [
            "UU国际品牌，始终以信任与信誉为核心 官网： 6A.com 实力铸就品牌 新会员好礼 注册送28U 首存500，送 68U！ 二三存再送 8888U！ 推荐好友 红包福袋，每日 8888U！",
            "【2028体育】TG全网最大信誉平台 玩家首选 全网每月投流费用高达千万 免实名 专属网址: 2028606.com N1国际U台 n10788.com U存U提出款无上限",
            "实力无需喧哗 市场已见高低 官方飞投 @GF9Y 视讯： DB PP CQ9 索莱尔 彩票： PC28 港彩 福彩 体彩 电子｜捕鱼｜棋牌｜体育｜哈希 OK游戏中心 入驻300万U 信誉 无数大额秒出已验",
            "#付费广告 大额 出款无忧 #东南亚顶级高爆电子台 ！ USDT存出款，东南亚盘总首选U台 不限ip 在122平台用200人民币中220万",
        ];
        for ad in ads {
            assert!(is_harmful_ad(ad), "ad not caught: {ad}");
        }
        let news = [
            "芽庄一家由中国人经营的赌场被端！ 现场收缴筹码超400万美元，29人当场落网 12月1日，越南庆和省公安厅通报，警方已对29名越南及外籍人员采取临时羁押措施，调查涉嫌赌博及组织赌博罪。",
            "越南岘港开审超67万亿盾洗钱大案：97名被告受审，涉勾结柬埔寨犯罪团伙 共97名被告受审。起诉书显示，团伙成员非法买卖数千个银行账户",
            "#网友爆料 ： 11月24日，缅甸果敢老街东城惠民公寓被警察包围，这名受害者是从国内被骗招到老街的，过来以后才知道是搞诈骗，不愿意做",
        ];
        for n in news {
            assert!(!is_harmful_ad(n), "news dropped as an ad: {n}");
        }
        // Four ads in twelve posts is below the casino-feed share, so the rules accept it.
        let mut msgs: Vec<&str> = ads.to_vec();
        msgs.extend(news);
        msgs.extend(["第94届国际刑警组织全体大会在中国香港开幕", "中国与乌兹别克斯坦同意进一步深化公共安全领域合作", "华裔男子领导跨国诈骗集团骗取全美330多名长者逾1.47亿美元获刑20年", "金三角特区深夜开始往外拉人", "波贝某公司开始招人了"]);
        let v = rule_verdict(&sample("东南亚大事件-聚焦时事 @TX100", "东南亚新闻 投稿爆料", &msgs), LanguageScope::Chinese);
        assert_eq!(v, Verdict::Accept);
    }

    #[test]
    fn name_banned_series_are_taken_down_but_posts_mentioning_the_word_are_not() {
        for title in ["初夜-江苏", "初夜-少妇", "初夜-长期"] {
            let v = rule_verdict(&sample(title, "", &[]), LanguageScope::Chinese);
            assert!(matches!(v, Verdict::Reject(RejectReason::Policy, _)), "{title}: {v:?}");
            assert!(RejectReason::Policy.is_harmful(), "blacklisted, not just retired");
        }
        let novel = sample("言情小说连载", "每日更新古风言情", &["第十二章 洞房初夜，红烛摇曳", "第十三章 回门"]);
        assert_eq!(rule_verdict(&novel, LanguageScope::Chinese), Verdict::Accept);
    }

    #[test]
    fn a_cross_promotion_block_in_the_description_does_not_make_a_channel_gray() {
        let boiler = "【华人在外】广告介绍 @Guanggao 华人百万社群 @huaren 求职甩人 @qiuzhi 出海公司招聘 @chuhai 🔍AV搜片群 @AVpian";
        assert_eq!(rule_verdict(&sample("中文语言安装包 @zhongwen", boiler, &[]), LanguageScope::Chinese), Verdict::Accept);
        assert!(matches!(
            rule_verdict(&sample("菲律宾⛴出海公司生活联盟", boiler, &[]), LanguageScope::Chinese),
            Verdict::Reject(RejectReason::Fraud, _)
        ));
    }

    #[test]
    fn contact_only_cards_without_posts_are_pure_ads() {
        // Production case @ovozzl: a phone number and nothing else.
        let ad = sample("哈尔滨商务ktv 哈尔滨商k 真空摸摸唱", "哈尔滨商k 电话微信 19870051683", &[]);
        assert!(matches!(rule_verdict(&ad, LanguageScope::Chinese), Verdict::Reject(RejectReason::PureAd, _)));
        assert!(!RejectReason::PureAd.is_harmful(), "offline, not blacklisted");
        assert!(is_contact_only_ad("咨询微信: kdk_8899 飞机 @kdk_boss", false));
        // A protected channel (no visible posts) with a real description stays.
        assert!(!is_contact_only_ad("好久不涩了— 欢迎一起涩涩 争取日更", false));
        // The same contact line on a channel that posts content stays.
        assert!(!is_contact_only_ad("哈尔滨商k 电话微信 19870051683", true));
        // A group's chat is invisible to us: its contact-only description proves nothing.
        let mut group = sample("武汉狼友聚集地", "门店电报客服联系： @liuruyanx 电话预约：#15088980255 广告商务合作：", &[]);
        group.is_group = true;
        assert_eq!(rule_verdict(&group, LanguageScope::Chinese), Verdict::Accept);
        // An ordinary group with a short rule line and an admin handle is not an ad card.
        assert!(!is_contact_only_ad("禁止广告 @group_admin", false));
        // A community group listing its office phone among real information stays.
        assert!(!is_contact_only_ad("阳光小区业主交流群 物业电话 13800001111 邻里互助 闲置转让 失物招领 停车信息", false));
    }

    #[test]
    fn scam_industry_groups_are_fraud_but_reporting_on_them_is_not() {
        for title in ["🏆狗推合作大群🧧", "灰产资源🚀🚀🚀交流", "🔴灰产亿万富翁交流群🔴", "华助会✈️狗推分社"] {
            let v = rule_verdict(&sample(title, "", &[]), LanguageScope::Chinese);
            assert!(matches!(v, Verdict::Reject(RejectReason::Fraud, _)), "{title}: {v:?}");
        }
        let news = sample(
            "东南亚大事件-聚焦时事",
            "东南亚新闻 投稿爆料",
            &["国际刑警组织推出“银色通告”追查黑产", "园区深夜开始往外拉人", "警方端掉一个狗推窝点"],
        );
        assert_eq!(rule_verdict(&news, LanguageScope::Chinese), Verdict::Accept);
    }

    #[test]
    fn one_group_under_several_usernames_is_one_chat() {
        let a = chat(1, "haoren", "【国人在外】总交流群@haoren", 38917);
        let b = chat(2, "guoan", "【国人在外】总交流群@haoren", 38921);
        assert!(same_chat(&a, &b));
        // The handle the title names wins, even though it is longer.
        let mut v = [b.clone(), a.clone()];
        v.sort_by_key(username_rank);
        assert_eq!(v[0].username.as_deref(), Some("haoren"));
        // Otherwise the less throwaway-looking handle wins.
        let x = chat(3, "wsy9512", "🏆狗推合作大群🧧", 15565);
        let y = chat(4, "pianrenqun", "🏆狗推合作大群🧧", 15565);
        let mut v = [x.clone(), y.clone()];
        v.sort_by_key(username_rank);
        assert_eq!(v[0].username.as_deref(), Some("pianrenqun"));

        // Different sizes, kinds or descriptions are different chats.
        assert!(!same_chat(&a, &chat(5, "other", "【国人在外】总交流群@haoren", 20000)));
        let mut ch = chat(6, "c", "【国人在外】总交流群@haoren", 38917);
        ch.peer_type = "channel".into();
        assert!(!same_chat(&a, &ch));
        let mut desc = chat(7, "d", "【国人在外】总交流群@haoren", 38917);
        desc.about = "另一个群".into();
        assert!(!same_chat(&a, &desc));
        // Cloned spam titles on tiny chats are not merged.
        assert!(!same_chat(&chat(8, "p", "导航", 41), &chat(9, "q", "导航", 41)));
    }

    #[test]
    fn rejects_casinos_but_not_ordinary_mentions() {
        let casino = sample("8T娱乐城 官方-频道", "首存送100% 每日返水 USDT存取", &[]);
        assert!(matches!(rule_verdict(&casino, LanguageScope::Chinese), Verdict::Reject(RejectReason::Gambling, _)));
        let news = sample("财经早报", "每日宏观与股市要闻", &["今天彩票中心公布了年度销量数据"]);
        assert_eq!(rule_verdict(&news, LanguageScope::Chinese), Verdict::Accept, "one weak word is not a casino");
    }

    #[test]
    fn casino_brands_disguised_as_av_channels_are_caught() {
        for title in ["8T娱乐城A.V频道", "UU国际丨赢钱俱乐部", "6G全球丨官方爆奖俱乐部"] {
            let s = sample(title, "每日更新", &[]);
            assert!(matches!(rule_verdict(&s, LanguageScope::Chinese), Verdict::Reject(RejectReason::Gambling, _)), "{title}");
        }
    }

    #[test]
    fn minor_coded_sexual_channels_are_blocked_or_held() {
        let red = sample("反差少女萝莉白虎学生", "", &[]);
        assert!(matches!(rule_verdict(&red, LanguageScope::Chinese), Verdict::Reject(RejectReason::Csam, _)));
        let ambiguous = sample("COS二次元福利", "每日更新私拍", &[]);
        assert!(matches!(rule_verdict(&ambiguous, LanguageScope::Chinese), Verdict::Review(_)));
        let adult = sample("日本精品av 中文字幕", "美少女 无码 高清", &[]);
        assert_eq!(rule_verdict(&adult, LanguageScope::Chinese), Verdict::Accept, "美少女 is adult-genre vocabulary");
        let drawn = sample("极乐净土 | 二次元动漫里番绝版收容", "", &[]);
        assert!(matches!(rule_verdict(&drawn, LanguageScope::Chinese), Verdict::Review(_)), "drawn porn is held for a human");
        let anime = sample("动漫新番资讯", "每周番剧更新表", &[]);
        assert_eq!(rule_verdict(&anime, LanguageScope::Chinese), Verdict::Accept);
        let sfw = sample("考研学生资料分享", "历年真题与笔记", &[]);
        assert_eq!(rule_verdict(&sfw, LanguageScope::Chinese), Verdict::Accept);
    }

    #[test]
    fn child_safety_is_checked_per_post_not_across_posts() {
        // One post pairs a minor-coded term with sexual context: hold, don't reject.
        let held = sample("日本AV 中文字幕", "成人影片合集", &["今日更新", "萝莉 色色 合集"]);
        assert!(matches!(rule_verdict(&held, LanguageScope::Chinese), Verdict::Review(n) if n.contains("萝莉")));
        // The minor term and the sexual term sit in different posts: no pairing.
        let apart = sample("影视资源", "每日更新", &["小学生作文选", "无码高清合集"]);
        assert_eq!(rule_verdict(&apart, LanguageScope::Chinese), Verdict::Accept);
        // A hard-block phrase in any post still rejects the channel.
        let hard = sample("资源分享", "每日更新", &["出售儿童色情资源"]);
        assert!(matches!(rule_verdict(&hard, LanguageScope::Chinese), Verdict::Reject(RejectReason::Csam, _)));
    }

    #[test]
    fn channels_carrying_some_casino_ads_are_kept_but_casino_channels_are_not() {
        let ad = "🎰 百家乐 真人视讯 首充送彩金 点击注册";
        let carrier = sample("日本AV 中文字幕", "每日更新成人影片", &["新片上线 高清中字", ad, "经典合集 无码", "今日推荐 女优新作"]);
        assert_eq!(rule_verdict(&carrier, LanguageScope::Chinese), Verdict::Accept, "1 of 4 posts is an ad");
        let casino = sample("UU国际", "每日福利", &[ad, ad, "今日推荐", ad]);
        assert!(matches!(rule_verdict(&casino, LanguageScope::Chinese), Verdict::Reject(RejectReason::Gambling, _)), "3 of 4 posts are ads");
    }

    #[test]
    fn tiny_directory_groups_are_link_farms_but_big_directories_are_not() {
        let mut farm = sample("中文搜索导航群组【搜你所想】", "", &[]);
        farm.member_count = 25;
        assert!(matches!(rule_verdict(&farm, LanguageScope::Chinese), Verdict::Reject(RejectReason::SpamDirectory, _)));
        let mut official = sample("老九传媒 官方导航中转", "官方资源导航", &[]);
        official.member_count = 48_000;
        assert_eq!(rule_verdict(&official, LanguageScope::Chinese), Verdict::Accept);
    }

    #[test]
    fn rejects_fraud_services() {
        let s = sample("U商担保", "专业跑分 代收代付 码商合作", &[]);
        assert!(matches!(rule_verdict(&s, LanguageScope::Chinese), Verdict::Reject(RejectReason::Fraud, _)));
    }

    #[test]
    fn language_gate_keeps_chinese_with_links_and_drops_others() {
        let zh = sample("资源导航", "https://t.me/abc @channel_one 每日更新高清资源合集", &["点击加入 https://t.me/+abcdefghijk"]);
        assert_eq!(rule_verdict(&zh, LanguageScope::Chinese), Verdict::Accept);
        let ru = sample("Новости Walt", "Официальный канал кошелька", &["Бонусы для пользователей"]);
        assert!(matches!(rule_verdict(&ru, LanguageScope::Chinese), Verdict::Reject(RejectReason::OffLanguage, _)));
        let en = sample("TON Tech", "Technical updates for TON developers", &["New release of the SDK"]);
        assert!(matches!(rule_verdict(&en, LanguageScope::Chinese), Verdict::Reject(RejectReason::OffLanguage, _)));
        assert_eq!(rule_verdict(&en, LanguageScope::Any), Verdict::Accept);
        let ja = sample("新作情報", "毎日更新のおすすめ作品", &[]);
        assert_eq!(rule_verdict(&ja, LanguageScope::Chinese), Verdict::Accept, "kana counts as CJK");
    }

    #[test]
    fn single_casino_ads_are_detected() {
        assert!(is_harmful_ad("🎰 百家乐 真人视讯 首充送彩金 点击注册"));
        assert!(!is_harmful_ad("4K 高清中字完整版"));
    }

    #[test]
    fn rule_gate_keeps_the_scoring_evidence_behind_its_verdict() {
        // 被网赌拒绝：给出分数、命中帖数与阈值，且命中的那一条标了 hit。
        let casino = sample("8T娱乐城 官方-频道", "首存送100% 每日返水 USDT存取", &[]);
        let gate = rule_gate(&casino, LanguageScope::Chinese);
        assert!(matches!(gate.verdict, Verdict::Reject(RejectReason::Gambling, _)));
        let g = gate.checks.iter().find(|c| c.key == "gambling").expect("gambling check");
        assert!(g.hit, "gambling fired: {g:?}");
        assert!(g.value.contains("分"), "{}", g.value);
        assert_eq!(g.threshold, "≥3 分 或 ≥半数帖");
        assert!(gate.checks.iter().any(|c| c.key == "csam_card" && !c.hit), "earlier gates recorded as passed");
        // 通过：没有命中项，但每一项的实测值都在（打分依据 = 证据，不是重算）。
        let ok = sample("中文搜索导航群组【搜你所想】", "官方资源导航 每日更新", &["今日更新"]);
        let gate = rule_gate(&ok, LanguageScope::Chinese);
        assert_eq!(gate.verdict, Verdict::Accept);
        assert!(gate.checks.iter().all(|c| !c.hit));
        assert!(gate.checks.iter().any(|c| c.key == "language" && c.value.ends_with('%')), "language ratio recorded");
        assert!(gate.checks.iter().any(|c| c.key == "age_review"));
    }
}
