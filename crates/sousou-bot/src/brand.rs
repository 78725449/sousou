//! 品牌配置（已下沉到 `sousou-core::brand`）。
//!
//! 这里只做 re-export，并保留 `load(engine)` 包装以兼容 bot 内既有的
//! `crate::brand::load(engine)` 调用点（core 不依赖 `sousou-index`，
//! 因此真正读存储的是 `sousou_core::brand::load_from_storage`）。

use sousou_index::SearchEngine;

pub use sousou_core::brand::*;

/// 从引擎的存储层读取品牌配置并刷新进程内快照。
pub async fn load(engine: &SearchEngine) -> sousou_core::brand::Brand {
    load_from_storage(engine.storage.as_ref()).await
}
