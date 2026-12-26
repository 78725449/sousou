//! 通知层（唯一实现）：系统事件触发的「主动推送」统一走这里。
//!
//! 边界：
//! - 交互回执（用户刚点了按钮/发了命令，在等回复）仍由 handler 直接 `send_message`，不进本层；
//! - 系统事件（审核结果、封禁/解封、提现结果、子 Bot 停用、到期提醒…）统一 `enqueue`，
//!   由 `bot_jobs` 的 worker 发送：事件身份幂等（dedupe_key）、瞬时错误重试、终态错误直接完成。
//!
//! 模板：默认文案与覆盖值读写已下沉到 `sousou_core::notify_templates`
//! （`SETTINGS_KEY` / `NotifyTemplateSpec` / `TEMPLATES` / `spec` / `default_template`
//! / `allowed_vars` / `validate` / `load_overrides` / `effective_template` / `render`
//! / `vars_from_json`），本模块只做 re-export，bot 内既有 `crate::notify::*` 调用点不变。
//!
//! 覆盖值存 `app_settings.notify_templates`（JSON map），系统设置页可编辑、可恢复默认。
//! 变量解析复用 `body_vars::resolve_template`（同样已在 core）。

pub use sousou_core::notify_templates::*;
