//! 菜单样式模型：StyleSchema / StyleValue 与共享块样式字段。

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StyleFieldKind {
    Boolean,
    Number,
    Text,
    Columns,
    ButtonStyle,
    Enum,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleFieldSpec {
    pub key: String,
    pub label: String,
    pub kind: StyleFieldKind,
    #[serde(default)]
    pub default: Value,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StyleSchema {
    #[serde(default)]
    pub fields: Vec<StyleFieldSpec>,
}

impl StyleSchema {
    pub fn new(fields: Vec<StyleFieldSpec>) -> Self {
        Self { fields }
    }

    pub fn field(&self, key: &str) -> Option<&StyleFieldSpec> {
        self.fields.iter().find(|f| f.key == key)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StyleValue {
    Bool(bool),
    Number(f64),
    Text(String),
}

impl Default for StyleValue {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

impl StyleValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        match v {
            Value::Bool(b) => Some(Self::Bool(*b)),
            Value::Number(n) => n.as_f64().map(Self::Number),
            Value::String(s) => Some(Self::Text(s.clone())),
            _ => None,
        }
    }
}

pub fn shared_block_style_schema(columns: bool) -> StyleSchema {
    let mut fields = vec![
        StyleFieldSpec {
            key: "title".into(),
            label: "标题".into(),
            kind: StyleFieldKind::Text,
            default: Value::String(String::new()),
            options: vec![],
            min: None,
            max: None,
        },
        StyleFieldSpec {
            key: "max_items".into(),
            label: "最多显示".into(),
            kind: StyleFieldKind::Number,
            default: Value::Number(10.into()),
            options: vec![],
            min: Some(1.0),
            max: Some(50.0),
        },
        StyleFieldSpec {
            key: "show_index".into(),
            label: "显示序号".into(),
            kind: StyleFieldKind::Boolean,
            default: Value::Bool(false),
            options: vec![],
            min: None,
            max: None,
        },
        StyleFieldSpec {
            key: "show_icon".into(),
            label: "显示图标".into(),
            kind: StyleFieldKind::Boolean,
            default: Value::Bool(true),
            options: vec![],
            min: None,
            max: None,
        },
    ];
    if columns {
        fields.push(StyleFieldSpec {
            key: "columns".into(),
            label: "每行个数".into(),
            kind: StyleFieldKind::Columns,
            default: Value::Number(1.into()),
            options: vec!["1".into(), "2".into(), "3".into()],
            min: Some(1.0),
            max: Some(3.0),
        });
    }
    StyleSchema::new(fields)
}

pub fn button_style_schema() -> StyleSchema {
    StyleSchema::new(vec![StyleFieldSpec {
        key: "button_style".into(),
        label: "按钮样式".into(),
        kind: StyleFieldKind::ButtonStyle,
        default: Value::String("default".into()),
        options: vec![
            "default".into(),
            "primary".into(),
            "success".into(),
            "danger".into(),
        ],
        min: None,
        max: None,
    }])
}
