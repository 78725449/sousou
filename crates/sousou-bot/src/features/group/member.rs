//! Group member utility actions (/verify, /mygroup).

use sousou_core::action::{
    ActionBindingMode, ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract,
};
use sousou_core::ids::ActionId;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const VERIFY_ID: &str = "group.member.verify";
pub const MYGROUP_ID: &str = "group.member.mygroup";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(def(VERIFY_ID, "群内验证提示"), verify);
    registry.register(def(MYGROUP_ID, "查看本群资料"), mygroup);
}

fn def(id: &str, title: &str) -> ActionDef {
    ActionDef {
        id: ActionId::new(id),
        title: title.into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract::default(),
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn verify<'a>(_env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        ActionOutcome::Text("请回到群内点击「我不是机器人」验证按钮完成验证。".into())
    })
}

fn mygroup<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        let Some(gs) = env.ctx.engine().storage.get_group_settings(chat_id).await.ok().flatten() else {
            return ActionOutcome::Text("本群尚未配置群管设置。".into());
        };
        let text = format!(
            "👥 <b>{}</b>\n群内搜索：{}\n触发方式：{}\n关键词上限：{} 单位\n限速：{} / {} 次/分",
            crate::view_support::html_escape(&gs.chat_title),
            if gs.search_enabled { "开启" } else { "关闭" },
            if gs.trigger_mode == "all" { "所有消息" } else { "前缀" },
            gs.search_max_units,
            gs.search_rate_per_user_min,
            gs.search_rate_per_chat_min,
        );
        ActionOutcome::PrivateText {
            user_id: env.uid,
            text,
            fallback: format!("👥 {} 的群资料已私聊发送。", gs.chat_title),
        }
    })
}
