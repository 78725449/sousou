//! Bot 运行时上下文：单 BOT 实例共享的配置、存储与待续会话。
//!
//! 具体结构定义与 `CapabilityContext` 实现已迁到 `crate::context`（能力层契约旁）；
//! 这里重新导出，保持 `crate::handlers::BotRuntimeContext` 既有引用路径不变。
pub use crate::context::BotRuntimeContext;

impl BotRuntimeContext {
    /// 平台级 BOT 目录（env 主 BOT + DB 系统级 BOT）的唯一运行时读取入口。
    pub async fn platform_bot_directory(&self) -> crate::sub_bot::PlatformBotDirectory {
        let instances = self
            .engine
            .storage
            .list_bot_instances()
            .await
            .unwrap_or_default();
        crate::sub_bot::platform_bot_directory(&self.env_bot_usernames, &instances)
    }
}

pub const INPUT_FIELD_PLACEHOLDER: &str = "🔍 输入关键词搜索...";

/// 每个更新入口先取当前品牌快照：后台「系统设置 → 品牌配置」保存后无需重启 Bot。
pub(crate) fn live_ctx(mut ctx: BotRuntimeContext) -> BotRuntimeContext {
    ctx.brand = crate::brand::current();
    ctx
}
