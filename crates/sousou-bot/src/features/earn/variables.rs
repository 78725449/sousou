//! 赚取域变量定义（`earn.*` 变量模板与绑定）。

use std::collections::BTreeMap;

use sousou_core::ids::ActionId;
use sousou_core::action::{
    ValueKind, VariableDef, VariableField, VariableInputBinding, VariableTemplate,
    VariableTemplateLayout, VariableTemplateTarget,
};

pub fn definitions() -> Vec<VariableDef> {
    vec![
        VariableDef {
            key: "邀请链接".into(),
            title: "邀请链接".into(),
            description: String::new(),
            producer_action: ActionId::new(super::actions::SHARE_LINKS_QUERY_ID),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![
                VariableField { key: "label".into(), title: "文案".into(), kind: ValueKind::Text },
                VariableField { key: "url".into(), title: "链接".into(), kind: ValueKind::Text },
            ],
            templates: vec![VariableTemplate {
                key: "share_links".into(),
                title: "分享链接".into(),
                layout: VariableTemplateLayout { columns: Some(2), max_items: Some(2), max_rows: Some(1) },
                label_field: Some("label".into()),
                target: VariableTemplateTarget::Url {
                    url: VariableInputBinding::ItemField { key: "url".into() },
                },
            }],
        },
        VariableDef {
            key: "官方频道链接".into(),
            title: "官方频道链接".into(),
            description: String::new(),
            producer_action: ActionId::new(super::actions::OFFICIAL_CHANNEL_QUERY_ID),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![
                VariableField { key: "url".into(), title: "链接".into(), kind: ValueKind::Text },
            ],
            templates: vec![VariableTemplate {
                key: "official_channel_link".into(),
                title: "官方频道".into(),
                layout: VariableTemplateLayout { columns: Some(1), max_items: Some(1), max_rows: Some(1) },
                label_field: None,
                target: VariableTemplateTarget::Url {
                    url: VariableInputBinding::ItemField { key: "url".into() },
                },
            }],
        },
    ]
}
