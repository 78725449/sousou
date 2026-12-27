//! V5 MenuDoc runtime renderer.
//!
//! It consumes only the frozen catalog (`ActionDef`/`VariableDef`) + MenuDoc and
//! the single ActionRegistry. No legacy capability/module mapping is consulted.

use sousou_core::{HotStore};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use sousou_core::action::{
    ActionEffect, ContractViolation, OrchestrationCatalog, VariableDef, VariableInputBinding,
    VariableTemplate, VariableTemplateTarget,
};
use sousou_core::ids::{PageId};
use sousou_core::menu::contract::{ButtonBinding, MenuDoc};
use sousou_core::view::{ButtonSpec, PageView};
use url::Url;

use crate::actions::{
    interaction::{self, InteractionPayload},
    ActionEnv, ActionInput, ActionOutcome, ActionRegistry, RewardCheckPort,
};
use crate::context::BotRuntimeContext;

struct NoReward;
#[async_trait::async_trait]
impl RewardCheckPort for NoReward {
    async fn user_display_name(&self, _uid: i64) -> Option<String> { None }
    async fn user_bio(&self, _uid: i64) -> Option<String> { None }
    async fn channel_member(&self, _channel: &str, _uid: i64) -> Option<bool> { None }
}

fn fnv1a(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub fn page_callback(page_id: &PageId) -> String {
    format!("v5p:{:016x}", fnv1a(page_id.as_str()))
}

pub fn resolve_page_callback(doc: &MenuDoc, data: &str) -> Option<PageId> {
    let token = data.strip_prefix("v5p:")?;
    doc.pages
        .keys()
        .find(|page_id| format!("{:016x}", fnv1a(page_id.as_str())) == token)
        .cloned()
}

fn value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn resolve_binding(row: &BTreeMap<String, Value>, binding: &VariableInputBinding) -> Option<Value> {
    match binding {
        VariableInputBinding::ItemField { key } => row.get(key).cloned(),
        VariableInputBinding::Literal { value } => Some(value.clone()),
    }
}

fn validate_inputs(def: &sousou_core::action::ActionDef, inputs: &BTreeMap<String, Value>) -> Result<(), String> {
    for (key, value) in inputs {
        let Some(field) = def.input.fields.iter().find(|f| f.key == *key) else {
            return Err(format!("动作 `{}` 不接受输入字段 `{key}`", def.id));
        };
        let ok = match &field.kind {
            sousou_core::action::ValueKind::Text => value.is_string(),
            sousou_core::action::ValueKind::Number => {
                value.is_number() || value.as_str().is_some_and(|v| v.parse::<i64>().is_ok())
            }
            sousou_core::action::ValueKind::Bool => {
                value.is_boolean() || value.as_str().is_some_and(|v| v.parse::<bool>().is_ok())
            }
            sousou_core::action::ValueKind::Select { options } => value
                .as_str()
                .is_some_and(|v| options.iter().any(|o| o.value == v)),
        };
        if !ok {
            return Err(format!("动作 `{}` 输入 `{key}` 类型不匹配", def.id));
        }
    }
    Ok(())
}

/// Tokens minted while rendering one page. Nothing is written to storage until
/// the whole page is built, so one render costs one write pass (`join_all`)
/// instead of one storage round-trip per button interleaved with the build.
type PendingInteractions = Vec<interaction::PendingInteraction>;

fn pending_token(
    pending: &mut PendingInteractions,
    preview: bool,
    payload: InteractionPayload,
) -> String {
    let ttl = if preview {
        interaction::PREVIEW_INTERACTION_TOKEN_TTL_MS
    } else {
        interaction::INTERACTION_TOKEN_TTL_MS
    };
    let item = interaction::mint_pending_with_ttl(payload, ttl);
    let token = item.token.clone();
    pending.push(item);
    token
}

async fn template_button(
    ctx: &BotRuntimeContext,
    doc: &MenuDoc,
    page_id: &str,
    variable_key: &str,
    button_id: &str,
    button_label: &str,
    uid: i64,
    chat_id: i64,
    template: &VariableTemplate,
    row: &BTreeMap<String, Value>,
    row_index: u32,
    pending: &mut PendingInteractions,
) -> Option<ButtonSpec> {
    // The write itself happens once per render (see `store_pending`); `ctx` is
    // still needed for the preview TTL.
    let preview = ctx.preview;
    let label = template
        .label_field
        .as_deref()
        .and_then(|field| row.get(field))
        .and_then(value_text)
        .unwrap_or_else(|| button_label.to_string());
    let source = |b: ButtonSpec| b.with_menu_source(Some(button_id), Some(variable_key), Some(&template.key), Some(row_index));
    match &template.target {
        VariableTemplateTarget::Action { action_id, input_bindings } => {
            let mut inputs = BTreeMap::new();
            for (input_key, binding) in input_bindings {
                let value = resolve_binding(row, binding)?;
                inputs.insert(input_key.clone(), value);
            }
            let preview_inputs = inputs.clone();
            let token = pending_token(
                pending,
                preview,
                InteractionPayload::ActionInvocation {
                    action_id: action_id.to_string(),
                    inputs,
                    origin_page_id: Some(page_id.to_string()),
                    origin_region_key: Some(variable_key.to_string()),
                    origin_button_id: Some(button_id.to_string()),
                    uid,
                    chat_id,
                    expires_at_unix_ms: 0,
                },
            );
            Some(source(
                ButtonSpec::callback(label, format!("mi:{token}"))
                    .with_preview_action(action_id.to_string(), preview_inputs),
            ))
        }
        VariableTemplateTarget::Url { url } => {
            let raw = resolve_binding(row, url).and_then(|v| value_text(&v))?;
            Url::parse(&raw).ok().map(|url| source(ButtonSpec::url(label, url.to_string())))
        }
        VariableTemplateTarget::Page { page_id: target } => {
            let raw = resolve_binding(row, target).and_then(|v| value_text(&v))?;
            let target = PageId::new(raw);
            doc.pages.contains_key(&target).then(|| source(ButtonSpec::callback(label, page_callback(&target))))
        }
    }
}

fn merged_inputs(variable: &VariableDef, override_inputs: Option<&BTreeMap<String, Value>>) -> BTreeMap<String, Value> {
    let mut inputs = variable.producer_inputs.clone();
    if let Some(overrides) = override_inputs {
        for (k, v) in overrides {
            inputs.insert(k.clone(), v.clone());
        }
    }
    inputs
}

/// 生产动作返回的结果行（`ActionOutcome::Data { rows, .. }` 里的 `rows`）。
type ProducerRows = Vec<BTreeMap<String, Value>>;

/// P-11：生产结果单页内的复用缓存。
///
/// 缓存值只可能是 `ActionOutcome::Data { rows, next_inputs }`（其余变体不进缓存），
/// 而 `rows` 是 `Vec<BTreeMap<String, Value>>`（可能几十上百行 JSON），每次命中都
/// 深拷贝整份 `ActionOutcome` 代价很高。这里只存这两项的 `Arc`，命中时 `Arc::clone`
/// 即可（只增引用计数），出口处再解引用克隆给调用方。
type ProducerOutcomeCache =
    BTreeMap<String, Arc<(ProducerRows, Option<BTreeMap<String, Value>>)>>;

async fn producer_outcome(
    _ctx: &BotRuntimeContext,
    catalog: &OrchestrationCatalog,
    registry: &ActionRegistry,
    variable: &VariableDef,
    env: &ActionEnv<'_>,
    runtime_inputs: Option<&BTreeMap<String, Value>>,
    cache: &mut ProducerOutcomeCache,
) -> Result<Option<ActionOutcome>, String> {
    let Some(def) = catalog.action(&variable.producer_action) else {
        return Err(format!("变量 `{}` 的生产动作 `{}` 未注册", variable.key, variable.producer_action));
    };
    if def.effect != ActionEffect::Read {
        return Err(format!("变量 `{}` 的生产动作 `{}` 不是只读动作", variable.key, variable.producer_action));
    }
    let inputs = merged_inputs(variable, runtime_inputs);
    validate_inputs(def, &inputs)?;
    let key = format!(
        "{}:{}",
        variable.producer_action,
        serde_json::to_string(&inputs).unwrap_or_default()
    );
    if let Some(hit) = cache.get(&key) {
        // Arc::clone：不再深拷贝 rows。
        let (rows, next_inputs) = Arc::clone(hit).as_ref().clone();
        return Ok(Some(ActionOutcome::Data { rows, next_inputs }));
    }
    let mut input = ActionInput::empty();
    for (k, v) in &inputs {
        input = input.with(k.clone(), v.clone());
    }
    let outcome = registry.execute(variable.producer_action.as_str(), env, input).await;
    match outcome {
        ActionOutcome::Data { rows, next_inputs } => {
            if let Some(next) = &next_inputs {
                validate_inputs(def, next)?;
            }
            let shared = Arc::new((rows, next_inputs));
            cache.insert(key, Arc::clone(&shared));
            let (rows, next_inputs) = shared.as_ref().clone();
            Ok(Some(ActionOutcome::Data { rows, next_inputs }))
        }
        _ => Ok(None),
    }
}

async fn next_page_button(
    ctx: &BotRuntimeContext,
    page_id: &str,
    variable_key: &str,
    template_key: Option<&str>,
    next_inputs: &BTreeMap<String, Value>,
    uid: i64,
    chat_id: i64,
    pending: &mut PendingInteractions,
) -> ButtonSpec {
    let preview = ctx.preview;
    let token = pending_token(
        pending,
        preview,
        InteractionPayload::RegionContinuation {
            page_id: page_id.to_string(),
            region_key: variable_key.to_string(),
            next_inputs: next_inputs.clone(),
            uid,
            chat_id,
            expires_at_unix_ms: 0,
        },
    );
    ButtonSpec::callback("下一页", format!("mi:{token}"))
        .with_menu_source(None, Some(variable_key), template_key, None)
        .with_preview_inputs(next_inputs.clone())
}

fn region_env<'a>(
    ctx: &'a BotRuntimeContext,
    uid: i64,
    chat_id: i64,
    display_name: &'a str,
    page_id: &'a str,
    variable_key: &'a str,
    reward: &'a dyn RewardCheckPort,
) -> ActionEnv<'a> {
    ActionEnv {
        ctx,
        uid,
        display_name,
        chat_id: Some(chat_id),
        in_private_chat: chat_id == uid,
        page_id: Some(page_id),
        button_id: None,
        origin_page_id: Some(page_id),
        origin_region_key: Some(variable_key),
        message_id: None,
        reply_to_message_id: None,
        reply_to_user_id: None,
        moderation: None,
        reward,
        channel_ops: None,
    }
}

async fn variable_rows(
    ctx: &BotRuntimeContext,
    doc: &MenuDoc,
    catalog: &OrchestrationCatalog,
    registry: &ActionRegistry,
    page_id: &str,
    button_id: &str,
    button_label: &str,
    uid: i64,
    chat_id: i64,
    display_name: &str,
    variable: &VariableDef,
    template: &VariableTemplate,
    runtime_inputs: Option<&BTreeMap<String, Value>>,
    cache: &mut ProducerOutcomeCache,
    pending: &mut PendingInteractions,
) -> Result<(Vec<Vec<ButtonSpec>>, Option<BTreeMap<String, Value>>), String> {
    let reward = NoReward;
    let env = region_env(ctx, uid, chat_id, display_name, page_id, &variable.key, &reward);
    let outcome = producer_outcome(ctx, catalog, registry, variable, &env, runtime_inputs, cache).await?;
    let (mut rows, next_inputs) = match outcome {
        Some(ActionOutcome::Data { rows, next_inputs }) => (rows, next_inputs),
        _ => (Vec::new(), None),
    };
    // A template whose action has no per-item input bindings is a single static
    // button (e.g. 推荐位 -> 换一批). Producer rows feed the body text; they are
    // not repeated as identical buttons and must not trip template capacity.
    let is_static = matches!(
        &template.target,
        VariableTemplateTarget::Action { input_bindings, .. } if input_bindings.is_empty()
    );
    if is_static {
        rows = vec![BTreeMap::new()];
    }
    let columns = template.layout.columns.unwrap_or(1).max(1) as usize;
    let max_rows = template.layout.max_rows.unwrap_or(u8::MAX) as usize;
    let max_items = template.layout.max_items.map(|v| v as usize).unwrap_or(usize::MAX);
    let capacity = max_items.min(columns.saturating_mul(max_rows));
    if rows.len() > capacity {
        return Err(format!(
            "结果区 `{}` 返回 {} 项，超过模板 `{}` 容量 {}；生产者必须分页或提升模板容量，禁止静默截断",
            variable.key, rows.len(), template.key, capacity
        ));
    }
    let mut out = Vec::new();
    let mut source_index = 0u32;
    for chunk in rows.chunks(columns) {
        let mut line = Vec::new();
        for row in chunk {
            if let Some(button) = template_button(
                ctx, doc, page_id, &variable.key, button_id, button_label, uid, chat_id, template, row, source_index,
                pending,
            ).await {
                line.push(button);
            }
            source_index = source_index.saturating_add(1);
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    Ok((out, next_inputs))
}

async fn collect_body_variables(
    ctx: &BotRuntimeContext,
    catalog: &OrchestrationCatalog,
    registry: &ActionRegistry,
    page: &sousou_core::menu::contract::PageDoc,
    page_id: &str,
    uid: i64,
    chat_id: i64,
    display_name: &str,
    runtime_inputs: &BTreeMap<String, BTreeMap<String, Value>>,
    cache: &mut ProducerOutcomeCache,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for key in &page.inserted_variables {
        let Some(var) = catalog.variable(key) else { continue; };
        let reward = NoReward;
        let env = region_env(ctx, uid, chat_id, display_name, page_id, &var.key, &reward);
        let overrides = runtime_inputs.get(key);
        let Some(ActionOutcome::Data { rows, .. }) = producer_outcome(
            ctx, catalog, registry, var, &env, overrides, cache,
        ).await? else { continue; };
        if rows.is_empty() { continue; }
        let lines: Vec<String> = rows.iter().map(|row| {
            let label = var.templates.first().and_then(|t| t.label_field.as_deref())
                .and_then(|f| row.get(f)).and_then(value_text);
            match label {
                Some(text) => text,
                None => row.values().filter_map(value_text).collect::<Vec<_>>().join(" · "),
            }
        }).filter(|s| !s.trim().is_empty()).collect();
        if !lines.is_empty() { out.insert(key.clone(), lines.join("\n")); }
    }
    Ok(out)
}
/// Body 刷新时，把调用方给出的 inputs 只应用于声明了这些字段的正文结果区。
pub async fn body_refresh_inputs(
    ctx: &BotRuntimeContext,
    page_id: &str,
    inputs: &BTreeMap<String, Value>,
    mode: crate::menu::MenuMode,
) -> BTreeMap<String, BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    if inputs.is_empty() {
        return out;
    }
    let effective = crate::menu::resolve_effective_menu(ctx, mode).await;
    let catalog = crate::menu::catalog();
    let pid = PageId::new(page_id);
    let Some(page) = effective.doc.page(&pid) else { return out; };
    for key in &page.inserted_variables {
        let Some(variable) = catalog.variable(key) else { continue; };
        let Some(def) = catalog.action(&variable.producer_action) else { continue; };
        let all_declared = inputs.keys().all(|k| def.input.fields.iter().any(|f| f.key == *k));
        if all_declared {
            out.insert(key.clone(), inputs.clone());
        }
    }
    out
}

/// `MenuDoc::validate` walks every page and button against the whole catalog on
/// each render, yet the answer only changes when the doc text changes. Key the
/// verdict on a stable FNV-1a digest of the serialized doc (renders see a freshly
/// parsed `MenuDoc` with no revision number attached — `EffectiveMenu.revision`
/// is not threaded through `render_page_with_state`). The cache is a single-slot
/// memo so a stale entry can never be reused after a save.
fn doc_digest(doc: &MenuDoc) -> u64 {
    match serde_json::to_string(doc) {
        Ok(text) => fnv1a(&text),
        // Unserializable doc: fall back to hashing the debug shape so the entry
        // is still only reused for the same in-memory doc instance.
        Err(_) => fnv1a(&format!("{doc:?}")),
    }
}

fn validate_doc_cached(doc: &MenuDoc, catalog: &OrchestrationCatalog) -> Result<(), String> {
    static LAST_VALIDATED: Mutex<Option<(u64, Vec<ContractViolation>)>> = Mutex::new(None);
    let key = doc_digest(doc);
    if let Some(cached) = LAST_VALIDATED
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().filter(|(k, _)| *k == key).map(|(_, v)| v.clone()))
    {
        return if cached.is_empty() {
            Ok(())
        } else {
            Err(format!("MenuDoc validation failed: {cached:?}"))
        };
    }
    let issues = doc.validate(catalog);
    if let Ok(mut slot) = LAST_VALIDATED.lock() {
        *slot = Some((key, issues.clone()));
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(format!("MenuDoc validation failed: {issues:?}"))
    }
}

/// Render one persisted MenuDoc page (no runtime region overrides).
pub async fn render_page(
    ctx: &BotRuntimeContext,
    doc: &MenuDoc,
    catalog: &OrchestrationCatalog,
    registry: &ActionRegistry,
    page_id: &str,
    uid: i64,
    display_name: &str,
) -> Result<PageView, String> {
    render_page_with_state(ctx, doc, catalog, registry, page_id, uid, display_name, None, &BTreeMap::new()).await
}

/// Render one persisted MenuDoc page with per-region runtime input overrides.
/// `chat_id` defaults to `uid` for private chats; group/channel callers pass the
/// actual chat id so interaction tokens are chat-bound.
pub async fn render_page_with_state(
    ctx: &BotRuntimeContext,
    doc: &MenuDoc,
    catalog: &OrchestrationCatalog,
    registry: &ActionRegistry,
    page_id: &str,
    uid: i64,
    display_name: &str,
    chat_id: Option<i64>,
    runtime_inputs: &BTreeMap<String, BTreeMap<String, Value>>,
) -> Result<PageView, String> {
    validate_doc_cached(doc, catalog)?;
    let chat_id = chat_id.unwrap_or(uid);
    let pid = PageId::new(page_id);
    let page = doc.page(&pid).ok_or_else(|| format!("page not found: {page_id}"))?;
    let mut producer_cache: ProducerOutcomeCache = BTreeMap::new();
    let mut pending: PendingInteractions = Vec::new();
    let body_vars = collect_body_variables(
        ctx, catalog, registry, page, page_id, uid, chat_id, display_name, runtime_inputs, &mut producer_cache,
    ).await?;
    let body = crate::body_vars::resolve_template_owned(
        &page.body_template,
        &ctx.brand,
        &body_vars,
    );
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    let buttons = doc.buttons_of_page(&pid);
    let mut idx = 0usize;
    let mut variable_button_vars = BTreeSet::new();
    let mut emitted_controls = BTreeSet::new();
    while idx < buttons.len() {
        let slot = buttons[idx].slot;
        let mut line = Vec::new();
        while idx < buttons.len() && buttons[idx].slot == slot {
            let button = buttons[idx];
            idx += 1;
            if !button.enabled { continue; }
            match &button.binding {
                ButtonBinding::Page { page_id: target } => {
                    line.push(
                        ButtonSpec::callback(button.label.clone(), page_callback(target))
                            .with_menu_source(Some(button.id.as_str()), None, None, None),
                    );
                }
                ButtonBinding::Action { action_id } => {
                    let token = pending_token(
                        &mut pending,
                        ctx.preview,
                        InteractionPayload::ActionInvocation {
                            action_id: action_id.to_string(),
                            inputs: BTreeMap::new(),
                            origin_page_id: Some(page_id.to_string()),
                            origin_region_key: None,
                            origin_button_id: Some(button.id.to_string()),
                            uid,
                            chat_id,
                            expires_at_unix_ms: 0,
                        },
                    );
                    line.push(
                        ButtonSpec::callback(button.label.clone(), format!("mi:{token}"))
                            .with_menu_source(Some(button.id.as_str()), None, None, None)
                            .with_preview_action(action_id.to_string(), BTreeMap::new()),
                    );
                }
                ButtonBinding::Url { url } => {
                    if Url::parse(url).is_ok() {
                        line.push(
                            ButtonSpec::url(button.label.clone(), url.clone())
                                .with_menu_source(Some(button.id.as_str()), None, None, None),
                        );
                    }
                }
                ButtonBinding::Variable { variable_key, template_key } => {
                    if !line.is_empty() {
                        rows.push(std::mem::take(&mut line));
                    }
                    variable_button_vars.insert(variable_key.clone());
                    let Some(variable) = catalog.variable(variable_key) else { continue; };
                    let Some(template) = variable.templates.iter().find(|t| &t.key == template_key) else { continue; };
                    let overrides = runtime_inputs.get(variable_key);
                    let (region_rows, next_inputs) = variable_rows(
                        ctx, doc, catalog, registry, page_id, button.id.as_str(), &button.label, uid, chat_id, display_name,
                        variable, template, overrides, &mut producer_cache, &mut pending,
                    ).await?;
                    rows.extend(region_rows);
                    if variable.pagination && emitted_controls.insert(variable_key.clone()) {
                        if let Some(next) = next_inputs {
                            let mut merged = overrides.cloned().unwrap_or_default();
                            merged.extend(next);
                            rows.push(vec![next_page_button(
                                ctx, page_id, variable_key, Some(template.key.as_str()), &merged, uid, chat_id,
                                &mut pending,
                            ).await]);
                        }
                    }
                }
                ButtonBinding::Unbound => {}
            }
        }
        if !line.is_empty() {
            rows.push(line);
        }
    }
    // A body-only variable region (no variable button slot) may still expose a pagination control.
    for key in &page.inserted_variables {
        if variable_button_vars.contains(key) || emitted_controls.contains(key) { continue; }
        let Some(variable) = catalog.variable(key) else { continue; };
        if !variable.pagination { continue; }
        let reward = NoReward;
        let env = region_env(ctx, uid, chat_id, display_name, page_id, key, &reward);
        if let Some(ActionOutcome::Data { next_inputs: Some(next), .. }) = producer_outcome(
            ctx, catalog, registry, variable, &env, runtime_inputs.get(key), &mut producer_cache,
        ).await? {
            let mut merged = runtime_inputs.get(key).cloned().unwrap_or_default();
            merged.extend(next);
            rows.push(vec![next_page_button(ctx, page_id, key, None, &merged, uid, chat_id, &mut pending).await]);
            emitted_controls.insert(key.clone());
        }
    }
    // One write pass for every interaction token this page minted.
    interaction::store_pending(ctx, pending).await;
    let title = if page.title.trim().is_empty() { page_id.to_string() } else { page.title.clone() };
    let body = if body.trim().is_empty() { title.clone() } else { body };
    Ok(PageView::new(title, body).with_rows(rows))
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::test_ctx;
    use sousou_core::ids::{ButtonId, PageId};
    use sousou_core::menu::contract::{PageDoc, ButtonDoc};
    use sousou_core::view::ButtonKind;
    use sousou_storage::MemoryStorage;
    use sousou_core::StorageRepository;

    async fn seed_categories(storage: &MemoryStorage) {
        for (slug, emoji, name) in [("movies", "🎬", "影视"), ("music", "🎵", "音乐")] {
            storage
                .upsert_hot_category(&sousou_core::HotCategory {
                    id: 0,
                    slug: slug.into(),
                    emoji: emoji.into(),
                    name: name.into(),
                    keywords: Vec::new(),
                    sort: 10,
                    enabled: true,
                })
                .await
                .unwrap();
        }
    }

    fn discover_doc() -> MenuDoc {
        let start = PageId::new("cmd:bot:start");
        let discover = PageId::new("cmd:bot:discover");
        let mut doc = MenuDoc::default();
        doc.pages.insert(start.clone(), PageDoc::new("开始"));
        doc.pages.insert(
            discover.clone(),
            PageDoc {
                title: "发现".into(),
                body_template: "发现更多内容".into(),
                inserted_variables: vec!["分类".into()],
                enabled: true,
            },
        );
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:start-discover"),
            start,
            "发现",
            ButtonBinding::Page { page_id: discover.clone() },
        ));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:discover-categories"),
            discover,
            "分类",
            ButtonBinding::Variable {
                variable_key: "分类".into(),
                template_key: "category_list".into(),
            },
        ));
        doc
    }

    #[tokio::test]
    async fn discover_vertical_renders_variable_and_executes_category_action() {
        let (ctx, storage) = test_ctx(false).await;
        seed_categories(&storage).await;
        let registry = crate::compose::build_registry();
        let catalog = crate::features::catalog(&registry);
        let doc = discover_doc();
        assert!(doc.validate(&catalog).is_empty());

        let start = render_page(
            &ctx, &doc, &catalog, &registry, "cmd:bot:start", 42, "tester",
        )
        .await
        .unwrap();
        let discover_btn = &start.rows[0][0];
        assert_eq!(discover_btn.kind, ButtonKind::Callback);
        let discover_page = resolve_page_callback(&doc, &discover_btn.target).unwrap();
        assert_eq!(discover_page.as_str(), "cmd:bot:discover");

        let page = render_page(
            &ctx, &doc, &catalog, &registry, "cmd:bot:discover", 42, "tester",
        )
        .await
        .unwrap();
        assert!(page.rows.iter().any(|row| !row.is_empty()), "category grid missing");
        let first = page.rows.iter().flatten().next().unwrap();
        assert!(first.target.starts_with("mi:"), "{}", first.target);
        assert_eq!(first.source_button_id.as_deref(), Some("btn:discover-categories"));
        assert_eq!(first.source_region_key.as_deref(), Some("分类"));
        assert_eq!(first.source_template_key.as_deref(), Some("category_list"));
        let token = first.target.strip_prefix("mi:").unwrap();
        let payload = interaction::load(&ctx, token, 42, 42).await.unwrap();
        let InteractionPayload::ActionInvocation { action_id, inputs, .. } = payload else {
            panic!("expected action invocation token");
        };
        assert_eq!(action_id, "discover.category_keywords.open");
        let mut input = ActionInput::empty();
        for (k, v) in inputs { input = input.with(k, v); }
        assert!(input.str("category_id").is_some());
        let reward = NoReward;
        let env = ActionEnv {
            ctx: &ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true,
            page_id: Some("cmd:bot:discover"), button_id: Some("btn:discover-categories"),
            origin_page_id: Some("cmd:bot:discover"),
            origin_region_key: Some("分类"),
            message_id: None,
            reply_to_message_id: None,
            reply_to_user_id: None,
            moderation: None,
            reward: &reward, channel_ops: None,
        };
        let out = registry.execute(&action_id, &env, input).await;
        assert!(matches!(out, ActionOutcome::Page(_)), "{out:?}");

        // 29 categories exceed the 3x9 grid: the result region exposes a next-page
        // continuation instead of silently truncating rows.
        let next_btn = page.rows.last().and_then(|r| r.last()).unwrap();
        assert_eq!(next_btn.text, "下一页");
        assert_eq!(next_btn.source_region_key.as_deref(), Some("分类"));
        let next_payload = interaction::load(
            &ctx, next_btn.target.strip_prefix("mi:").unwrap(), 42, 42,
        ).await.unwrap();
        let InteractionPayload::RegionContinuation { region_key, next_inputs, .. } = next_payload else {
            panic!("expected region continuation token");
        };
        assert_eq!(region_key, "分类");
        assert_eq!(next_inputs.get("page").and_then(|v| v.as_i64()), Some(1));

        let mut overrides = BTreeMap::new();
        overrides.insert("分类".to_string(), next_inputs);
        let second_page = render_page_with_state(
            &ctx, &doc, &catalog, &registry, "cmd:bot:discover", 42, "tester", Some(42), &overrides,
        ).await.unwrap();
        let second_first = second_page.rows.iter().flatten().next().unwrap();
        assert_ne!(second_first.text, first.text, "second page should start at category 28");
        assert!(second_first.target.starts_with("mi:"));
    }

    fn overflow_producer<'a>(
        _env: &'a ActionEnv<'a>,
        _input: ActionInput,
    ) -> crate::actions::ActionFuture<'a> {
        Box::pin(async move {
            let rows = (0..3).map(|i| BTreeMap::from([
                ("title".to_string(), Value::from(format!("item-{i}"))),
            ])).collect();
            ActionOutcome::Data { rows, next_inputs: None }
        })
    }

    #[tokio::test]
    async fn variable_template_capacity_overflow_is_rejected_not_truncated() {
        use sousou_core::action::{
            ActionBindingMode, ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract,
            ActionOutputField, ActionOutputKind, OrchestrationCatalog, ValueKind, VariableDef,
            VariableField, VariableInputBinding, VariableTemplate, VariableTemplateLayout,
            VariableTemplateTarget,
        };
        let (ctx, _) = test_ctx(false).await;
        let mut registry = ActionRegistry::new();
        registry.register(ActionDef {
            id: sousou_core::ids::ActionId::new("test.overflow"),
            title: "溢出测试".into(),
            description: String::new(),
            input: ActionInputSchema::default(),
            output: ActionOutputContract {
                kind: ActionOutputKind::Data,
                fields: vec![ActionOutputField { key: "title".into(), label: "标题".into(), kind: ValueKind::Text }],
            },
            effect: ActionEffect::Read,
            binding_mode: ActionBindingMode::Producer,
        }, overflow_producer);
        let catalog = OrchestrationCatalog {
            actions: registry.defs(),
            entrypoints: vec![],
            variables: vec![VariableDef {
                key: "溢出".into(),
                title: "溢出".into(),
                description: String::new(),
                producer_action: sousou_core::ids::ActionId::new("test.overflow"),
                producer_inputs: BTreeMap::new(),
                pagination: false,
                fields: vec![VariableField { key: "title".into(), title: "标题".into(), kind: ValueKind::Text }],
                templates: vec![VariableTemplate {
                    key: "grid".into(),
                    title: "网格".into(),
                    layout: VariableTemplateLayout { columns: Some(2), max_items: Some(2), max_rows: Some(1) },
                    label_field: Some("title".into()),
                    target: VariableTemplateTarget::Action {
                        action_id: sousou_core::ids::ActionId::new("test.overflow"),
                        input_bindings: BTreeMap::from([(
                            "title".to_string(),
                            VariableInputBinding::ItemField { key: "title".to_string() },
                        )]),
                    },
                }],
            }],
        };
        let page_id = PageId::new("cmd:bot:overflow");
        let mut doc = MenuDoc::default();
        doc.pages.insert(page_id.clone(), PageDoc {
            title: "溢出".into(),
            body_template: "正文".into(),
            inserted_variables: vec!["溢出".into()],
            enabled: true,
        });
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:overflow"),
            page_id.clone(),
            "溢出按钮",
            ButtonBinding::Variable { variable_key: "溢出".into(), template_key: "grid".into() },
        ));
        let err = render_page(&ctx, &doc, &catalog, &registry, "cmd:bot:overflow", 42, "tester")
            .await
            .expect_err("overflow must be rejected");
        assert!(err.contains("禁止静默截断"), "{err}");
    }
}
