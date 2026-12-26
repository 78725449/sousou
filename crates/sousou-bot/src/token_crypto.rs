//! 子 Bot Token 加密存储 —— **唯一实现已下沉 `sousou_core::token_crypto`**（A-5 第一步）。
//! 本模块只做 re-export，保持既有 `crate::token_crypto::*` / `sousou_bot::token_crypto::*` 路径可用。
pub use sousou_core::token_crypto::*;
