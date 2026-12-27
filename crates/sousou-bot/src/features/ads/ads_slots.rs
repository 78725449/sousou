//! 广告位查询动作。

use std::collections::BTreeMap;

use serde_json::Value;
use sousou_core::action::{
    ActionBindingMode, ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract,
    ActionOutputField, ActionOutputKind, ValueKind,
};
use sousou_core::ids::ActionId;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome};

use super::actions::SLOTS_QUERY_ID;

pub(super) fn slots_query_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(SLOTS_QUERY_ID), title: "查询广告位".into(), description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![
                ActionOutputField { key: "slot_id".into(), label: "广告位 ID".into(), kind: ValueKind::Number },
                ActionOutputField { key: "title".into(), label: "广告位".into(), kind: ValueKind::Text },
            ],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

pub(super) fn slots_query<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let slots = env.ctx.storage().list_ad_slots(false).await.unwrap_or_default();
        let rows = slots.into_iter().map(|slot| {
            BTreeMap::from([
                ("slot_id".to_string(), Value::from(slot.id)),
                ("title".to_string(), Value::from(slot.name)),
            ])
        }).collect();
        ActionOutcome::Data { rows, next_inputs: None }
    })
}
