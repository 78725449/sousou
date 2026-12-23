//! Menu orchestration v3 domain contract.
//! Pure data + validation; no storage, Telegram or HTTP dependencies.

pub mod action;
pub mod doc;
pub mod lint;
pub mod plan;
pub mod rule;
pub mod store;
pub mod style;

pub use action::*;
pub use doc::*;
pub use lint::*;
pub use plan::*;
pub use rule::*;
pub use store::*;
pub use style::*;

pub const MENU_SCHEMA_VERSION: u32 = 3;
pub const MAX_MENU_DEPTH: usize = 3;
pub const MAX_KEY_LEN: usize = 12;
pub const MAX_CALLBACK_BYTES: usize = 64;
pub const ROOT_PAGE_KEY: &str = "root";

pub fn is_valid_short_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && key.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// 10 位 base62 由调用方生成；这里只做确定性兜底，保证同名输入得到稳定 key。
pub fn short_key_from_seed(seed: &str, prefix: char) -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for b in seed.as_bytes() {
        h1 ^= *b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 = h2.rotate_left(5) ^ (*b as u64);
        h2 = h2.wrapping_mul(0x9e3779b97f4a7c15);
    }
    let mut out = String::with_capacity(MAX_KEY_LEN);
    out.push(prefix);
    for _ in 0..(MAX_KEY_LEN - 1) {
        out.push(ALPHABET[(h1 % ALPHABET.len() as u64) as usize] as char);
        h1 = h1.rotate_right(7) ^ h2;
        h2 = h2.wrapping_add(0x9e3779b97f4a7c15);
    }
    out
}
