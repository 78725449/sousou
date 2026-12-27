//! 采集完成策略（`CrawlCompletionPolicy`）。

use crate::web_mirror::{AccountKind, WebMirrorCrawlOutput};

/// 不同主体的 F（全量收录）完成策略。
///
/// - 频道：有界历史翻页完成（到达历史起点或达到 `max_messages` 上限）；
/// - 群组：主体档案 + 活跃指标 + 分类/风险标记完成，不要求全量历史。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrawlCompletionPolicy {
    ChannelFull,
    GroupProfile,
}

impl CrawlCompletionPolicy {
    pub fn for_kind(kind: AccountKind) -> Self {
        match kind {
            AccountKind::Group => Self::GroupProfile,
            _ => Self::ChannelFull,
        }
    }

    pub fn satisfied(&self, output: &WebMirrorCrawlOutput) -> bool {
        match self {
            Self::ChannelFull => output.kind == AccountKind::Channel && output.history_complete,
            Self::GroupProfile => {
                output.kind == AccountKind::Group
                    && !output.peer.title.trim().is_empty()
                    && output.peer.member_count > 0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel_html() -> &'static str {
        r#"<html><body>
          <div class="tgme_channel_info"><div class="tgme_channel_info_header_title">频道</div></div>
          <div class="tgme_widget_message" data-post="ch/2">
            <div class="tgme_widget_message_text">new</div>
          </div>
          <div class="tgme_widget_message" data-post="ch/1">
            <div class="tgme_widget_message_text">old</div>
          </div>
        </body></html>"#
    }

    fn group_html() -> &'static str {
        r#"<html><body><div class="tgme_page">
          <div class="tgme_page_title"><span dir="auto">Group Title</span></div>
          <div class="tgme_page_extra">17 212 members, 71 online</div>
          <div class="tgme_page_description">group about</div>
          <a class="tgme_action_button_new" href="tg://resolve?domain=g">View in Telegram</a>
        </div></body></html>"#
    }

    #[test]
    fn channel_f_requires_completed_bounded_history() {
        let mut out = crate::web_mirror::WebMirrorScraper::parse_mirror_html("ch", channel_html(), 300).unwrap();
        let policy = CrawlCompletionPolicy::for_kind(out.kind);
        assert_eq!(policy, CrawlCompletionPolicy::ChannelFull);
        assert!(!policy.satisfied(&out), "history not paged yet");
        out.history_complete = true;
        assert!(policy.satisfied(&out));
    }

    #[test]
    fn group_f_is_profile_and_activity_metrics_without_full_history() {
        let out = crate::web_mirror::WebMirrorScraper::parse_mirror_html("g", group_html(), 300).unwrap();
        let policy = CrawlCompletionPolicy::for_kind(out.kind);
        assert_eq!(policy, CrawlCompletionPolicy::GroupProfile);
        assert!(out.documents.is_empty());
        assert!(policy.satisfied(&out));
    }
}
