use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// A menu button's "what happens after click" verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionVerb {
    OpenPage,
    Run,
    Search,
    OpenUrl,
    OpenWebapp,
    CopyText,
    DynamicVar,
    PromptInput,
    Text,
    NavBack,
    NavHome,
}

impl ActionVerb {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenPage => "open_page",
            Self::Run => "run",
            Self::Search => "search",
            Self::OpenUrl => "open_url",
            Self::OpenWebapp => "open_webapp",
            Self::CopyText => "copy_text",
            Self::DynamicVar => "dynamic_var",
            Self::PromptInput => "prompt_input",
            Self::Text => "text",
            Self::NavBack => "nav_back",
            Self::NavHome => "nav_home",
        }
    }

    pub fn is_system_nav(self) -> bool {
        matches!(self, Self::NavBack | Self::NavHome)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArgFieldKind {
    Text,
    Number,
    Bool,
    Select { options: Vec<SelectOption> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgField {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub required: bool,
    #[serde(flatten)]
    pub kind: ArgFieldKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgSchema {
    #[serde(default)]
    pub fields: Vec<ArgField>,
}

impl ArgSchema {
    pub fn empty() -> Self {
        Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionSpec {
    pub key: String,
    pub module_key: String,
    pub theme: String,
    pub verb: ActionVerb,
    pub target: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub arg_schema: ArgSchema,
    #[serde(default)]
    pub custom_target: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub default_params: Value,
}

impl ActionSpec {
    pub fn catalog_key(&self) -> String {
        format!("{}:{}:{}", self.module_key, self.verb.as_str(), self.target)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionRef {
    pub key: String,
    pub module_key: String,
    pub verb: ActionVerb,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub params: Value,
    #[serde(default)]
    pub confirm: bool,
}

impl ActionRef {
    pub fn new(key: impl Into<String>, module_key: impl Into<String>, verb: ActionVerb) -> Self {
        Self {
            key: key.into(),
            module_key: module_key.into(),
            verb,
            target: String::new(),
            params: Value::Null,
            confirm: false,
        }
    }

    pub fn open_page(
        key: impl Into<String>,
        module_key: impl Into<String>,
        page_key: impl Into<String>,
    ) -> Self {
        let mut a = Self::new(key, module_key, ActionVerb::OpenPage);
        a.target = page_key.into();
        a
    }

    pub fn run(
        key: impl Into<String>,
        module_key: impl Into<String>,
        capability: impl Into<String>,
    ) -> Self {
        let mut a = Self::new(key, module_key, ActionVerb::Run);
        a.target = capability.into();
        a
    }

    pub fn nav(key: impl Into<String>, verb: ActionVerb) -> Self {
        Self::new(key, "system", verb)
    }

    pub fn catalog_key(&self) -> String {
        format!("{}:{}:{}", self.module_key, self.verb.as_str(), self.target)
    }

    pub fn target_args(&self) -> Vec<String> {
        match &self.params {
            Value::Object(map) => map
                .get("args")
                .and_then(|v| v.as_str())
                .map(|s| s.split(':').filter(|p| !p.is_empty()).map(str::to_string).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ActionArgs {
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
}

impl ActionArgs {
    pub fn from_value(v: &Value) -> Self {
        let values = v
            .as_object()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        Self { values }
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(Value::as_str)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }
}
