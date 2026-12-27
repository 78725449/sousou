//! 组合根（composition root）：把能力插件装配进动作注册表。
//!
//! 全仓**唯一的装配点**。`actions` 只管注册表机制（定义校验 / 分发），不认识 `features`；
//! 只有本模块同时认识 `features` 与 `actions`。于是依赖方向单向：
//! `compose → features`、`compose → actions`、`features → actions`（各插件注册自己的动作），
//! `actions` 不再反向依赖 `features`。
//!
//! 新增能力时：在该模块里加一行 `xxx::register(registry);`（见 `features::register_all`）。

use std::sync::{Arc, OnceLock};

use crate::actions::ActionRegistry;

/// 进程内唯一动作注册表。启动初始化时由各 feature 注册，重复 id 立即报错。
pub fn registry() -> &'static Arc<ActionRegistry> {
    static REGISTRY: OnceLock<Arc<ActionRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut reg = ActionRegistry::new();
        crate::features::register_all(&mut reg);
        Arc::new(reg)
    })
}

/// 供测试/工具使用：不依赖 OnceLock 的新注册表。
pub fn build_registry() -> ActionRegistry {
    let mut reg = ActionRegistry::new();
    crate::features::register_all(&mut reg);
    reg
}
