//! 主体增量采集状态机（SubjectCollector 的纯逻辑与状态落点）。
//!
//! F/E/D 表示已完成全量采集，Bot 管理员才持续接收频道新帖 / 群消息；
//! G 只是浅收录，不启动增量。权限丢失（被降权 / 被移出）立即停采。

use crate::{GroupSettings, StorageRepository, SubjectCollector, TgPeer};

/// 是否已进入“全量收录后生命周期”（F → E → D）；只有这一档才启动增量监听。
pub fn is_listening_tier(peer: &TgPeer) -> bool {
    peer.is_full_collected()
}

/// 当前设置 + 主体是否允许增量采集（权限 + 全量收录 + 未被标记失权）。
pub fn collector_allows(settings: &GroupSettings, peer: &TgPeer) -> bool {
    SubjectCollector::from_settings(settings.chat_id, "", settings).can_collect_subject(peer)
}

/// 成员状态变化（my_chat_member）后的 collector_state 纯函数。
///
/// - left（被移出/退群）→ `admin_lost`
/// - 仍是管理员且主体已全量收录 → `active`，否则 `inactive`（等 F 完成）
/// - 从管理员被降权为普通成员/受限 → `permission_lost`
pub fn collector_state_after_membership(
    previous_state: &str,
    was_admin: bool,
    left: bool,
    bot_admin: bool,
    full_collected: bool,
) -> &'static str {
    if left {
        return SubjectCollector::ADMIN_LOST;
    }
    if bot_admin {
        return if full_collected {
            SubjectCollector::ACTIVE
        } else {
            SubjectCollector::INACTIVE
        };
    }
    if was_admin || previous_state == SubjectCollector::ACTIVE {
        SubjectCollector::PERMISSION_LOST
    } else {
        SubjectCollector::INACTIVE
    }
}

/// F（全量采集）完成时由采集管线调用：若 Bot 仍是管理员，则激活增量监听。
/// 返回是否发生了状态写入。
pub async fn activate_subject_collection(storage: &dyn StorageRepository, username: &str) -> bool {
    let Some(mut gs) = storage
        .find_group_settings_by_username(username)
        .await
        .ok()
        .flatten()
    else {
        return false;
    };
    if !gs.bot_is_admin {
        return false;
    }
    if gs.collector_state == SubjectCollector::ACTIVE && gs.collector_verified_at.is_some() {
        return false;
    }
    gs.collector_state = SubjectCollector::ACTIVE.to_string();
    gs.collector_verified_at = Some(chrono::Utc::now());
    storage.upsert_group_settings(&gs).await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GroupSettings, TgPeer, PEER_STATUS_INDEXED};

    fn peer(tier: &str) -> TgPeer {
        TgPeer {
            id: 1,
            username: Some("demo".into()),
            invite_hash: None,
            peer_type: "channel".into(),
            title: "Demo".into(),
            about: String::new(),
            member_count: 10,
            online_count: 1,
            avg_views: 0.0,
            active_posters_ratio: 0.0,
            tgcred_score: 0.0,
            quality_score: 0.5,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: PEER_STATUS_INDEXED.into(),
            tier: tier.into(),
            tier_since: None,
            resident_account_id: None,
            last_crawled_msg_id: 0,
            last_message_at: None,
            updated_at: chrono::Utc::now(),
        }
    }

    fn settings(admin: bool, state: &str) -> GroupSettings {
        GroupSettings {
            bot_is_admin: admin,
            collector_state: state.into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_full_collected_subjects_with_admin_can_collect() {
        assert!(collector_allows(&settings(true, "active"), &peer("F")));
        assert!(collector_allows(&settings(true, "active"), &peer("E")));
        assert!(collector_allows(&settings(true, "inactive"), &peer("F"))); // F 已完成但状态尚未回写
        assert!(!collector_allows(&settings(true, "active"), &peer("G"))); // 浅收录不监听
        assert!(!collector_allows(&settings(false, "active"), &peer("F")));
        assert!(!collector_allows(&settings(true, "admin_lost"), &peer("F")));
        assert!(!collector_allows(&settings(true, "permission_lost"), &peer("F")));
    }

    #[test]
    fn membership_transitions_are_explicit() {
        assert_eq!(
            collector_state_after_membership("active", true, true, false, true),
            "admin_lost"
        );
        assert_eq!(
            collector_state_after_membership("active", true, false, false, true),
            "permission_lost"
        );
        assert_eq!(
            collector_state_after_membership("inactive", true, false, true, true),
            "active"
        );
        assert_eq!(
            collector_state_after_membership("inactive", true, false, true, false),
            "inactive"
        );
        assert_eq!(
            collector_state_after_membership("inactive", false, false, false, false),
            "inactive"
        );
    }
}
