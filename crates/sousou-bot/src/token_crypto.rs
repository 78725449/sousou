//! 子 Bot Token 加密存储。
//!
//! 避免引入额外加密库：用标准 HMAC-SHA256 作为 PRF 构造 CTR 流加密，
//! 再以独立 MAC key 做 Encrypt-then-MAC（完整性校验使用常量时间比较）。
//! 存储格式：`v1:` + hmac_sha256_hex(16 字节随机 nonce || 密文 || 32 字节 tag)。
//!
//! 主密钥来自环境变量 `BOT_TOKEN_ENC_KEY`：支持 64 位 hex 或任意口令（SHA-256 派生）。
//! 未配置时绑定子 Bot 会被拒绝，但主 Bot（env token）与既有功能不受影响。

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

pub const TOKEN_ENC_KEY_ENV: &str = "BOT_TOKEN_ENC_KEY";
const PREFIX: &str = "v1:";
const NONCE_LEN: usize = 16;
const TAG_LEN: usize = 32;

fn derive_master(raw: &str) -> Vec<u8> {
    let trimmed = raw.trim();
    if trimmed.len() == 64 {
        if let Ok(bytes) = hex::decode(trimmed) {
            if bytes.len() == 32 {
                return bytes;
            }
        }
    }
    Sha256::digest(trimmed.as_bytes()).to_vec()
}

fn master_key_from_env() -> Result<Vec<u8>, String> {
    let raw = std::env::var(TOKEN_ENC_KEY_ENV).unwrap_or_default();
    if raw.trim().is_empty() {
        return Err(format!(
            "未配置 {TOKEN_ENC_KEY_ENV}，无法加密/解密子 Bot Token（服务端环境变量）"
        ));
    }
    Ok(derive_master(&raw))
}

fn subkey(master: &[u8], label: &[u8]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(master).expect("HMAC accepts any key length");
    mac.update(b"sub-bot-token:v1:");
    mac.update(label);
    mac.finalize().into_bytes().into()
}

fn keystream(enc_key: &[u8], nonce: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut counter: u64 = 0;
    while out.len() < len {
        let mut mac = HmacSha256::new_from_slice(enc_key).expect("HMAC accepts any key length");
        mac.update(nonce);
        mac.update(&counter.to_be_bytes());
        out.extend_from_slice(&mac.finalize().into_bytes());
        counter = counter.wrapping_add(1);
    }
    out.truncate(len);
    out
}

fn seal_with_master(plain: &str, master: &[u8]) -> String {
    let enc_key = subkey(master, b"enc");
    let mac_key = subkey(master, b"mac");
    let nonce = *Uuid::new_v4().as_bytes();
    let bytes = plain.as_bytes();
    let stream = keystream(&enc_key, &nonce, bytes.len());
    let cipher: Vec<u8> = bytes.iter().zip(stream.iter()).map(|(a, b)| a ^ b).collect();
    let mut mac = HmacSha256::new_from_slice(&mac_key).expect("HMAC accepts any key length");
    mac.update(b"v1");
    mac.update(&nonce);
    mac.update(&cipher);
    let tag = mac.finalize().into_bytes();
    let mut payload = Vec::with_capacity(NONCE_LEN + cipher.len() + TAG_LEN);
    payload.extend_from_slice(&nonce);
    payload.extend_from_slice(&cipher);
    payload.extend_from_slice(&tag);
    format!("{PREFIX}{}", hex::encode(payload))
}

fn open_with_master(blob: &str, master: &[u8]) -> Result<String, String> {
    let Some(encoded) = blob.strip_prefix(PREFIX) else {
        return Err("不支持的 Token 密文格式".to_string());
    };
    let payload = hex::decode(encoded).map_err(|_| "Token 密文不是合法十六进制".to_string())?;
    if payload.len() < NONCE_LEN + TAG_LEN {
        return Err("Token 密文长度不足".to_string());
    }
    let (nonce, rest) = payload.split_at(NONCE_LEN);
    let (cipher, tag) = rest.split_at(rest.len() - TAG_LEN);
    let enc_key = subkey(master, b"enc");
    let mac_key = subkey(master, b"mac");
    let mut mac = HmacSha256::new_from_slice(&mac_key).expect("HMAC accepts any key length");
    mac.update(b"v1");
    mac.update(nonce);
    mac.update(cipher);
    mac.verify_slice(tag).map_err(|_| "Token 密文校验失败（密钥错误或数据被篡改）".to_string())?;
    let stream = keystream(&enc_key, nonce, cipher.len());
    let plain: Vec<u8> = cipher.iter().zip(stream.iter()).map(|(a, b)| a ^ b).collect();
    String::from_utf8(plain).map_err(|_| "Token 明文不是有效 UTF-8".to_string())
}

/// 加密 Token（读取环境变量主密钥）。
pub fn encrypt_token(plain: &str) -> Result<String, String> {
    let token = plain.trim();
    if token.is_empty() {
        return Err("Bot Token 不能为空".to_string());
    }
    let master = master_key_from_env()?;
    Ok(seal_with_master(token, &master))
}

/// 解密 Token（读取环境变量主密钥）。
pub fn decrypt_token(cipher: &str) -> Result<String, String> {
    let master = master_key_from_env()?;
    open_with_master(cipher, &master)
}

/// 仅用于后台显示的 Token 脱敏：保留 Bot 数字 ID，不泄露 secret。
pub fn mask_token(token: &str) -> String {
    let trimmed = token.trim();
    match trimmed.split_once(':') {
        Some((id, _)) => format!("{}:***", id.chars().take(8).collect::<String>()),
        None => "***".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_random_nonce() {
        let master = derive_master("test-master-key");
        let token = "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw";
        let a = seal_with_master(token, &master);
        let b = seal_with_master(token, &master);
        assert_ne!(a, b, "每次加密必须使用新的随机 nonce");
        assert!(a.starts_with(PREFIX));
        assert!(!a.contains("AAHdq"));
        assert_eq!(open_with_master(&a, &master).unwrap(), token);
        assert_eq!(open_with_master(&b, &master).unwrap(), token);
    }

    #[test]
    fn tamper_and_wrong_key_fail() {
        let master = derive_master("test-master-key");
        let cipher = seal_with_master("999:secret-token", &master);
        let mut bytes = hex::decode(cipher.strip_prefix(PREFIX).unwrap()).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        let tampered = format!("{PREFIX}{}", hex::encode(bytes));
        assert!(open_with_master(&tampered, &master).is_err());
        assert!(open_with_master(&cipher, &derive_master("another-key")).is_err());
        assert!(open_with_master("plain-token", &master).is_err());
    }

    #[test]
    fn masks_only_bot_id() {
        assert_eq!(mask_token("123456789:AAHdqTcv"), "12345678:***");
        assert_eq!(mask_token(""), "***");
    }
}
