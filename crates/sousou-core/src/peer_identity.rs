//! 主体（频道/群组）规范身份。
//!
//! 公开用户名是跨入口（Web 镜像 / MTProto / Bot / 后台）唯一稳定的主体键：
//! `TgPeer.id`、`IndexedDocument.peer_id`、`AdmissionReview.chat_id` 全部由它派生。
//! Telegram 的真实会话 `chat_id` 只属于 `GroupSettings`（Bot API 调用需要），二者不混用。

use sha2::{Digest, Sha256};

/// 公开用户名归一化：去空白、去前导 @、转小写。
pub fn normalize_public_username(username: &str) -> String {
    username.trim().trim_start_matches('@').to_ascii_lowercase()
}

/// 由用户名派生稳定的主体 ID（负数，避免与 Telegram 真实 chat_id 混淆）。
pub fn deterministic_peer_id(key: &str) -> i64 {
    let mut h = Sha256::new();
    h.update(key.to_ascii_lowercase().as_bytes());
    let d = h.finalize();
    let raw = i64::from_le_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]);
    -(raw.abs() % 9_000_000_000_000 + 1_000_000_000)
}

/// 规范化用户名后派生主体 ID；Bot / 后台一律用这个入口，保证与采集侧一致。
pub fn peer_id_for_username(username: &str) -> i64 {
    deterministic_peer_id(&normalize_public_username(username))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_id_is_case_and_at_insensitive() {
        let a = peer_id_for_username("@Demo_Channel");
        let b = peer_id_for_username("demo_channel");
        assert_eq!(a, b);
        assert!(a < 0);
        assert_eq!(deterministic_peer_id("demo_channel"), a);
    }
}
