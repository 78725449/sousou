//! 发现源解析：t.me / telegraph / tgstat 链接、@mention 与雪球目标。

use regex::Regex;
use sousou_core::{
    normalize_public_username, parse_telegram_link_target, CrawlMeta, CrawlSource, CrawlTask,
    TelegramLinkTarget,
};
use std::collections::HashSet;
use std::sync::LazyLock;


static PUBLIC_TME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:https?://)?(?:t\.me|telegram\.me)/(?:s/)?([a-zA-Z][a-zA-Z0-9_]{3,31})\b")
        .expect("public tme regex")
});

static MENTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[\s\(\[：:])@([a-zA-Z][a-zA-Z0-9_]{4,31})\b").expect("mention regex")
});

static TELEGRAPH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)https?://telegra\.ph/[^\s<>'\x22\)\]]+").expect("telegraph regex")
});

static TGSTAT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)tgstat\.(?:com|ru)/(?:[a-z]{2}/)?(?:channel|chat)/@([a-zA-Z][a-zA-Z0-9_]{3,31})").expect("tgstat regex")
});

/// Path segments of t.me links that are not chats.
const NOT_CHATS: &[&str] = &["s", "c", "joinchat", "addstickers", "addemoji", "share", "iv", "proxy", "socks", "setlanguage", "login", "boost", "addlist"];

/// Every public username in pasted text: TGStat channel/chat pages, t.me links and
/// @mentions, deduplicated in order of appearance, lowercased. Used to seed the crawler
/// from directory listings (TGStat rankings copied from a browser, curated lists ...).
pub fn extract_seed_usernames(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |name: &str| {
        let n = normalize_public_username(name);
        let valid = (5..=32).contains(&n.len()) && !NOT_CHATS.contains(&n.as_str()) && !n.ends_with('_');
        if valid && seen.insert(n.clone()) {
            out.push(n);
        }
    };
    for cap in TGSTAT_RE.captures_iter(text) {
        push(&cap[1]);
    }
    for cap in PUBLIC_TME_RE.captures_iter(text) {
        push(&cap[1]);
    }
    let spaced = format!(" {text}");
    for cap in MENTION_RE.captures_iter(&spaced) {
        push(&cap[1]);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SnowballTarget {
    PublicUsername(String),
    PrivateInviteHash(String),
    TelegraphUrl(String),
}

impl SnowballTarget {
    pub fn parse_single(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if let Some(cap) = TELEGRAPH_RE.find(trimmed) {
            return Some(Self::TelegraphUrl(cap.as_str().to_string()));
        }
        // Telegram 用户名 / 邀请链接的规范化统一归口 sousou-core，避免入口与爬虫两套规则漂移。
        match parse_telegram_link_target(trimmed)? {
            TelegramLinkTarget::PublicUsername(username) => Some(Self::PublicUsername(username)),
            TelegramLinkTarget::PrivateInviteHash(hash) => Some(Self::PrivateInviteHash(hash)),
        }
    }

    pub fn canonical_string(&self) -> String {
        match self {
            Self::PublicUsername(u) => format!("@{u}"),
            Self::PrivateInviteHash(h) => format!("https://t.me/+{h}"),
            Self::TelegraphUrl(url) => url.clone(),
        }
    }

    pub fn to_crawl_task(&self, source: &str, priority: i32, submitted_by: Option<i64>) -> CrawlTask {
        self.to_crawl_task_typed(CrawlSource::from_code(source), priority, submitted_by)
    }

    /// 类型化来源版本：新代码统一走这里，禁止再传裸字符串。
    pub fn to_crawl_task_typed(
        &self,
        source: CrawlSource,
        priority: i32,
        submitted_by: Option<i64>,
    ) -> CrawlTask {
        CrawlTask {
            target: self.canonical_string(),
            source,
            priority,
            submitted_by,
            stage: "shallow".to_string(),
            meta: CrawlMeta::default(),
        }
    }
}

/// Scans message text / channel bios / HTML for snowball discovery targets.
/// Telegram 目标扫描复用 core 统一解析；Telegraph 仍由本模块专属正则处理。
pub fn extract_snowball_targets(text: &str) -> Vec<SnowballTarget> {
    let mut found = HashSet::new();

    for m in TELEGRAPH_RE.find_iter(text) {
        found.insert(SnowballTarget::TelegraphUrl(m.as_str().to_string()));
    }
    for target in sousou_core::extract_telegram_link_targets(text) {
        found.insert(match target {
            TelegramLinkTarget::PublicUsername(username) => SnowballTarget::PublicUsername(username),
            TelegramLinkTarget::PrivateInviteHash(hash) => SnowballTarget::PrivateInviteHash(hash),
        });
    }

    found.into_iter().collect()
}


#[cfg(test)]
mod snowball_tests {
    use super::*;

    #[test]
    fn snowball_targets_share_core_telegram_normalization() {
        let got: HashSet<SnowballTarget> = extract_snowball_targets(
            "联系 @Alpha_Chan t.me/+InviteHashAbCdEf12345 https://t.me/Beta_Chan/9 https://telegra.ph/x",
        )
        .into_iter()
        .collect();
        assert_eq!(got.len(), 4);
        assert!(got.contains(&SnowballTarget::PublicUsername("alpha_chan".to_string())));
        assert!(got.contains(&SnowballTarget::PublicUsername("beta_chan".to_string())));
        assert!(got.contains(&SnowballTarget::PrivateInviteHash(
            "InviteHashAbCdEf12345".to_string()
        )));
        assert!(got.contains(&SnowballTarget::TelegraphUrl("https://telegra.ph/x".to_string())));
    }
}

#[cfg(test)]
mod seed_tests {
    use super::*;

    #[test]
    fn seed_usernames_come_from_tgstat_links_tme_links_and_mentions() {
        let pasted = "1 麻豆传媒 https://cn.tgstat.com/channel/@MaDou_TV 订阅 110k\n\
                      2 吃瓜 tgstat.com/zh/chat/@chigua_group\n\
                      3 https://t.me/s/news_cn 和 t.me/joinchat/AAAAA 以及 t.me/addstickers/xyz\n\
                      联系 @admin_x ，重复 https://t.me/madou_tv";
        assert_eq!(extract_seed_usernames(pasted), vec!["madou_tv", "chigua_group", "news_cn", "admin_x"]);
    }
}
