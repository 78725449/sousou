use async_trait::async_trait;
use serde_json::{json, Value};
use sousou_core::*;

use crate::handlers::BotRuntimeContext;
use crate::page_view::PageView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleStatus {
    Ready,
    Planned,
    Deprecated,
}

impl ModuleStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Planned => "planned",
            Self::Deprecated => "deprecated",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ModuleMeta {
    pub key: &'static str,
    pub title: &'static str,
    pub theme: &'static str,
    pub status: ModuleStatus,
    pub surfaces: &'static [&'static str],
    pub requires: &'static [&'static str],
    pub version: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct BlockSpec {
    pub key: &'static str,
    pub module_key: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub style: &'static str,
}

pub struct ModuleContext {
    pub ctx: BotRuntimeContext,
    pub uid: i64,
    pub display_name: String,
}

#[derive(Debug, Clone)]
pub struct ModuleError(pub String);

impl std::fmt::Display for ModuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ModuleError {}

pub fn page_plan(page: PageView) -> RenderPlan {
    let body_template = page.body_template.map(|m| RenderBodyTemplate {
        key: m.key,
        default_template: m.default_template,
        template: m.template,
        vars: m.vars,
    });
    let mut rows = Vec::with_capacity(page.rows.len());
    for row in page.rows {
        let mut out = Vec::with_capacity(row.len());
        for b in row {
            let action = match b.kind {
                crate::page_view::ButtonKind::Callback => RenderButtonAction::Callback { data: b.target },
                crate::page_view::ButtonKind::Url => RenderButtonAction::Url { url: b.target },
                crate::page_view::ButtonKind::WebApp => RenderButtonAction::Webapp { url: b.target },
                crate::page_view::ButtonKind::SwitchInline => RenderButtonAction::SwitchInline { query: b.target },
            };
            out.push(RenderButton {
                label: b.text,
                action,
                style: "default".into(),
                node_key: b.node_key,
                action_key: None,
            });
        }
        rows.push(out);
    }
    RenderPlan {
        title: page.title,
        body: page.body,
        blocks: Vec::new(),
        rows,
        capability: page.capability.map(str::to_string),
        page_key: None,
        node_key: None,
        new_message: false,
        body_template,
    }
}

#[async_trait]
pub trait CapabilityModule: Send + Sync {
    fn meta(&self) -> &'static ModuleMeta;
    fn blocks(&self) -> &'static [BlockSpec] {
        &[]
    }
    fn actions(&self) -> Vec<ActionSpec>;
    fn default_pages(&self) -> Vec<PageDoc> {
        Vec::new()
    }
    fn default_actions(&self) -> Vec<ActionRef> {
        Vec::new()
    }
    fn default_placements(&self) -> Vec<PlacementNode> {
        Vec::new()
    }
    fn allowed_variables(&self, _page_key: &str) -> &'static [&'static str] {
        &[]
    }
    async fn render_page(
        &self,
        _cx: &ModuleContext,
        page_key: &str,
        _params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        Err(ModuleError(format!("page {page_key} is not implemented")))
    }
    async fn handle_action(
        &self,
        _cx: &ModuleContext,
        action: &ActionRef,
        _args: &ActionArgs,
    ) -> std::result::Result<ActionOutcome, ModuleError> {
        Ok(ActionOutcome::Toast(format!("{} 暂未开放", action.target)))
    }
}

pub fn module_view(module: &dyn CapabilityModule) -> ModuleView {
    let meta = module.meta();
    ModuleView {
        key: meta.key.to_string(),
        title: meta.title.to_string(),
        theme: meta.theme.to_string(),
        status: meta.status.as_str().to_string(),
    }
}

pub fn page_open_action(meta: &ModuleMeta, page_key: &str, title: &str) -> ActionSpec {
    ActionSpec {
        key: format!("{}:open_page:{}", meta.key, page_key),
        module_key: meta.key.to_string(),
        theme: meta.theme.to_string(),
        verb: ActionVerb::OpenPage,
        target: page_key.to_string(),
        title: title.to_string(),
        description: String::new(),
        arg_schema: ArgSchema::empty(),
        custom_target: false,
        status: meta.status.as_str().to_string(),
        default_params: json!({}),
    }
}

pub fn run_action(meta: &ModuleMeta, capability: &str, title: &str, args: Value) -> ActionSpec {
    ActionSpec {
        key: format!("{}:run:{}", meta.key, capability),
        module_key: meta.key.to_string(),
        theme: meta.theme.to_string(),
        verb: ActionVerb::Run,
        target: capability.to_string(),
        title: title.to_string(),
        description: String::new(),
        arg_schema: ArgSchema::empty(),
        custom_target: false,
        status: meta.status.as_str().to_string(),
        default_params: args,
    }
}

pub fn system_actions() -> Vec<ActionSpec> {
    let mut out = Vec::new();
    for (verb, title) in [
        (ActionVerb::Search, "搜索关键词"),
        (ActionVerb::OpenUrl, "打开链接"),
        (ActionVerb::OpenWebapp, "打开小程序"),
        (ActionVerb::CopyText, "纯文本"),
        (ActionVerb::DynamicVar, "动态变量"),
        (ActionVerb::PromptInput, "先输入再执行"),
        (ActionVerb::Text, "显示文字"),
        (ActionVerb::NavBack, "返回上一页"),
        (ActionVerb::NavHome, "返回首页"),
    ] {
        out.push(ActionSpec {
            key: format!("system:{}:", verb.as_str()),
            module_key: "system".into(),
            theme: "system".into(),
            verb,
            target: String::new(),
            title: title.into(),
            description: String::new(),
            arg_schema: ArgSchema::empty(),
            custom_target: true,
            status: "ready".into(),
            default_params: json!({}),
        });
    }
    out
}

pub fn default_pages_from_modules() -> Vec<PageDoc> {
    let mut out = Vec::new();
    for module in all_modules() {
        out.extend(module.default_pages());
    }
    out
}

pub fn all_actions() -> Vec<ActionSpec> {
    let mut out = Vec::new();
    for module in all_modules() {
        out.extend(module.actions());
    }
    out.extend(system_actions());
    out
}

pub fn all_blocks() -> Vec<BlockSpec> {
    let mut out = crate::menu::blocks::shared_blocks().to_vec();
    for module in all_modules() {
        out.extend_from_slice(module.blocks());
    }
    out
}

pub fn find_action(module_key: &str, verb: ActionVerb, target: &str) -> Option<ActionSpec> {
    if module_key == "system" {
        return system_actions()
            .into_iter()
            .find(|a| a.verb == verb && (a.target == target || target.is_empty()));
    }
    all_modules()
        .into_iter()
        .flat_map(|m| m.actions())
        .find(|a| a.module_key == module_key && a.verb == verb && a.target == target)
}

pub fn find_module(key: &str) -> Option<&'static dyn CapabilityModule> {
    all_modules().iter().copied().find(|m| m.meta().key == key)
}

pub fn registry_view() -> RegistryView {
    let mut modules: Vec<ModuleView> = all_modules().iter().map(|m| module_view(*m)).collect();
    modules.push(ModuleView {
        key: "system".into(),
        title: "系统与通用".into(),
        theme: "system".into(),
        status: "ready".into(),
    });
    let targets: Vec<TargetView> = all_actions()
        .into_iter()
        .map(|a| TargetView {
            module_key: a.module_key,
            theme: a.theme,
            verb: a.verb,
            target: a.target,
            title: a.title,
            status: a.status,
            custom_target: a.custom_target,
        })
        .collect();
    let blocks: Vec<BlockView> = all_blocks()
        .into_iter()
        .map(|b| BlockView {
            module_key: b.module_key.to_string(),
            block_key: b.key.to_string(),
            title: b.title.to_string(),
        })
        .collect();
    let mut page_variables: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    for module in all_modules() {
        for page in module.default_pages() {
            let mut vars = page.allowed_variables;
            for v in module.allowed_variables(&page.page_key) {
                if !vars.iter().any(|x| x == v) {
                    vars.push((*v).to_string());
                }
            }
            page_variables.insert(page.page_key, vars);
        }
    }
    RegistryView {
        modules,
        targets,
        blocks,
        page_variables,
    }
}

pub fn schema_json() -> Value {
    let modules: Vec<Value> = all_modules()
        .iter()
        .map(|m| {
            let meta = m.meta();
            json!({
                "key": meta.key,
                "title": meta.title,
                "theme": meta.theme,
                "status": meta.status.as_str(),
                "surfaces": meta.surfaces,
                "requires": meta.requires,
                "version": meta.version,
                "blocks": m.blocks().iter().map(|b| json!({
                    "key": b.key, "title": b.title, "description": b.description, "style": b.style
                })).collect::<Vec<_>>(),
                "pages": m.default_pages().iter().map(|p| json!({
                    "page_key": p.page_key,
                    "title": p.title,
                    "variables": p.allowed_variables,
                    "scope_theme": p.scope_theme,
                    "blocks": p.blocks.iter().map(|b| json!({
                        "key": b.key, "block_key": b.block_key, "data": b.data
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "actions": m.actions().iter().map(action_spec_json).collect::<Vec<_>>(),
            })
        })
        .collect();
    let blocks: Vec<Value> = all_blocks()
        .into_iter()
        .map(|b| {
            json!({
                "key": b.key,
                "module_key": b.module_key,
                "title": b.title,
                "description": b.description,
                "style": b.style,
            })
        })
        .collect();
    let actions: Vec<Value> = all_actions().iter().map(action_spec_json).collect();
    json!({
        "modules": modules,
        "blocks": blocks,
        "actions": actions,
        "system_actions": system_actions().iter().map(action_spec_json).collect::<Vec<_>>(),
    })
}

fn action_spec_json(a: &ActionSpec) -> Value {
    json!({
        "key": a.key,
        "catalog_key": a.catalog_key(),
        "module_key": a.module_key,
        "theme": a.theme,
        "verb": a.verb.as_str(),
        "target": a.target,
        "title": a.title,
        "description": a.description,
        "arg_schema": a.arg_schema,
        "custom_target": a.custom_target,
        "status": a.status,
        "default_params": a.default_params,
    })
}

macro_rules! define_menu_modules {
    ($( $name:ident => $ty:ident ),* $(,)?) => {
        $(
            mod $name {
                include!(concat!("modules/", stringify!($name), ".rs"));
            }
        )*
        /// Static registry: one module file plus one line in this list.
        pub fn all_modules() -> &'static [&'static dyn CapabilityModule] {
            static MODULES: std::sync::OnceLock<Vec<&'static dyn CapabilityModule>> =
                std::sync::OnceLock::new();
            MODULES.get_or_init(|| {
                vec![$( &$name::$ty as &'static dyn CapabilityModule ),*]
            })
        }
    };
}

define_menu_modules!(
    discover => DiscoverModule,
    hot => HotModule,
    ranking => RankingModule,
    me => MeModule,
    earn => EarnModule,
    help => HelpModule,
    assets => AssetsModule,
    clone => CloneModule,
    ads => AdsModule,
    demo => DemoModule,
);
