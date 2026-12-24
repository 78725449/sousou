import { api } from '../../core.js';

const B62 = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz';

export function randomKey(prefix) {
  const bytes = new Uint8Array(11);
  if (globalThis.crypto && crypto.getRandomValues) crypto.getRandomValues(bytes);
  else for (let i = 0; i < bytes.length; i += 1) bytes[i] = Math.floor(Math.random() * 256);
  let out = prefix;
  for (let i = 0; i < 11; i += 1) out += B62[bytes[i] % B62.length];
  return out;
}

export function internalPageKey(nodeKey) { return `p:${nodeKey}`; }
export function nodeKeyOfPage(pageKey) { return String(pageKey || '').startsWith('p:') ? pageKey.slice(2) : null; }

export const editorState = {
  data: null,
  doc: null,
  schema: { modules: [], blocks: [], actions: [], system_actions: [] },
  systemBots: [],
  bot: '',
  hasMenu: false,
  publishedRevision: null,
  revisions: [],
  followersCount: 0,
  defaultDoc: null,
  pageKey: 'root',
  selectedNodeKey: null,
  selectedBlockKey: null,
  outlineQuery: '',
  previewMode: 'draft',
  previewUid: 0,
  previewName: '普通用户',
  preview: null,
  previewSeq: 0,
  livePreview: null,
  nodePreviews: {},
  profileOpen: false,
  profileData: null,
  profileTouched: false,
  profileForm: { name: '', short_description: '', description: '' },
  menuButtonOpen: false,
  lint: null,
  saving: false,
  saveTimer: null,
  onPreview: null,
  onLint: null,
  onSaved: null,
};

export function newBlankDoc() {
  return {
    schema_version: 3,
    root_text: '',
    start_hint_text: '',
    pages: {
      root: {
        page_key: 'root', title: '根菜单', body_template: '', blocks: [],
        allowed_variables: [], scope_theme: null, style: {}, rule: null, enabled: true,
      },
    },
    nodes: [],
    actions: {},
  };
}

export function ensurePage(doc, pageKey, title = '') {
  if (!doc.pages) doc.pages = {};
  if (!doc.pages[pageKey]) {
    doc.pages[pageKey] = {
      page_key: pageKey, title: title || (pageKey === 'root' ? '根菜单' : '内部页'),
      body_template: '', blocks: [], allowed_variables: [], scope_theme: null,
      style: {}, rule: null, enabled: true,
    };
  }
  return doc.pages[pageKey];
}

export function ensureDocShape(doc) {
  const d = doc && typeof doc === 'object' ? doc : newBlankDoc();
  d.schema_version = d.schema_version || 3;
  d.root_text = typeof d.root_text === 'string' ? d.root_text : '';
  d.start_hint_text = typeof d.start_hint_text === 'string' ? d.start_hint_text : '';
  d.pages = d.pages && typeof d.pages === 'object' ? d.pages : {};
  d.nodes = Array.isArray(d.nodes) ? d.nodes : [];
  d.actions = d.actions && typeof d.actions === 'object' ? d.actions : {};
  ensurePage(d, 'root');
  // 根欢迎语唯一保存于 root_text；把旧草稿里的 root page.body_template 归并后清掉。
  const rootPage = d.pages.root;
  if (rootPage && typeof rootPage.body_template === 'string' && rootPage.body_template.trim()) {
    if (!d.root_text.trim()) d.root_text = rootPage.body_template;
    delete rootPage.body_template;
  }
  for (const n of d.nodes) {
    if (!n.page_key) n.page_key = 'root';
    if (!n.style || typeof n.style !== 'object') n.style = {};
    if (!('enabled' in n)) n.enabled = true;
    if (!n.trigger) n.trigger = 'inline';
  }
  return d;
}

export function currentBot() {
  return editorState.bot;
}

export async function loadBotMenu(bot) {
  editorState.previewSeq = (editorState.previewSeq || 0) + 1;
  const q = bot ? `?bot=${encodeURIComponent(bot)}` : '';
  const [data, runtimeSchema] = await Promise.all([
    api(`/api/admin/bot-menu${q}`),
    api('/api/admin/orchestration-schema').catch(() => ({})),
  ]);
  editorState.data = data;
  editorState.schema = {
    ...(data.schema || { modules: [], blocks: [], actions: [], system_actions: [] }),
    body_vars: runtimeSchema.body_vars || { config: [], dynamic: [] },
    body_templates: runtimeSchema.body_templates || {},
    page_template_keys: runtimeSchema.page_template_keys || {},
    reply_keyboard: Array.isArray(runtimeSchema.reply_keyboard) ? runtimeSchema.reply_keyboard : [],
    input_field_placeholder: runtimeSchema.input_field_placeholder || '🔍 输入关键词搜索...',
  };
  editorState.systemBots = Array.isArray(data.system_bots) ? data.system_bots : [];
  editorState.bot = data.bot_username || bot || '';
  editorState.hasMenu = Boolean(data.has_menu);
  editorState.publishedRevision = data.published_revision ?? null;
  editorState.revisions = Array.isArray(data.revisions) ? data.revisions : [];
  editorState.followersCount = Number(data.followers_count) || 0;
  editorState.defaultDoc = data.default_doc || null;
  editorState.lint = data.lint && typeof data.lint === 'object' ? data.lint : null;
  editorState.doc = data.has_menu ? ensureDocShape(data.draft_doc) : null;
  editorState.pageKey = 'root';
  editorState.selectedNodeKey = null;
  editorState.selectedBlockKey = null;
  editorState.preview = null;
  editorState.livePreview = null;
  editorState.nodePreviews = {};
  editorState.profileOpen = false;
  editorState.profileData = null;
  editorState.profileTouched = false;
  editorState.profileForm = { name: '', short_description: '', description: '' };
  editorState._profileLoading = false;
  editorState._profileLoadError = '';
  editorState.menuButtonOpen = false;
  // 头像资料页全局一份：提前拉取，点开头像立即有内容，不把“点不开”赌在点击后的请求上。
  if (editorState.bot) {
    api('/api/admin/bot-profile').then((profileData) => {
      editorState.profileData = profileData;
      editorState._profileLoadError = '';
      if (!editorState.profileTouched) editorState.profileForm = { ...((profileData && profileData.profile) || {}) };
    }).catch(() => {});
  }
  return data;
}

export async function flushPendingSave() {
  if (editorState.saveTimer) {
    clearTimeout(editorState.saveTimer);
    editorState.saveTimer = null;
    await saveNow().catch(() => {});
    return;
  }
  let guard = 0;
  while (editorState.saving && guard < 100) {
    await new Promise((resolve) => setTimeout(resolve, 30));
    guard += 1;
  }
}

export async function selectBot(bot) {
  if (bot && bot !== editorState.bot) await flushPendingSave();
  await loadBotMenu(bot);
  if (editorState.doc) await refreshPreview();
  editorState.onPreview?.();
}

export function ensureDoc() {
  if (!editorState.doc) {
    editorState.doc = newBlankDoc();
  }
  return ensureDocShape(editorState.doc);
}

export function nodeByKey(key) {
  return (editorState.doc?.nodes || []).find((n) => n.node_key === key) || null;
}

export function childrenOf(pageKey) {
  const nodes = (editorState.doc?.nodes || []).filter((n) => n.page_key === pageKey);
  nodes.sort((a, b) => (Number(a.slot) || 0) - (Number(b.slot) || 0)
    || (Number(a.order) || 0) - (Number(b.order) || 0)
    || String(a.node_key).localeCompare(String(b.node_key)));
  return nodes;
}

export function hasChildren(nodeKey) {
  const pk = internalPageKey(nodeKey);
  return Boolean(editorState.doc?.pages?.[pk])
    || (editorState.doc?.nodes || []).some((n) => n.page_key === pk);
}

export function nodeDepth(nodeKey, guard = 0) {
  const node = nodeByKey(nodeKey);
  if (!node || guard > 16) return 0;
  if (!node.page_key || node.page_key === 'root') return 1;
  const parentKey = nodeKeyOfPage(node.page_key);
  if (!parentKey) return 1;
  return nodeDepth(parentKey, guard + 1) + 1;
}

export function nodeAction(node) {
  if (!node || !node.action_key) return null;
  return editorState.doc?.actions?.[node.action_key] || null;
}

export function moduleTheme(moduleKey) {
  if (!moduleKey) return null;
  if (moduleKey === 'system') return 'system';
  const mod = (editorState.schema.modules || []).find((m) => m.key === moduleKey);
  return mod?.theme || moduleKey;
}

export function scopeTheme(pageKey, guard = 0) {
  if (!pageKey || pageKey === 'root' || guard > 12) return null;
  const page = editorState.doc?.pages?.[pageKey];
  if (page?.scope_theme) return page.scope_theme;
  const ownerKey = nodeKeyOfPage(pageKey);
  if (!ownerKey) return null;
  const owner = nodeByKey(ownerKey);
  if (!owner) return null;
  const action = nodeAction(owner);
  if (action?.module_key) return moduleTheme(action.module_key);
  return scopeTheme(owner.page_key, guard + 1);
}

export function allowedVariables(pageKey) {
  const page = editorState.doc?.pages?.[pageKey];
  const own = Array.isArray(page?.allowed_variables) ? page.allowed_variables : [];
  const fromSchema = [];
  for (const mod of editorState.schema.modules || []) {
    for (const p of mod.pages || []) {
      if (p.page_key === pageKey) fromSchema.push(...(p.variables || []));
    }
  }
  return [...new Set([...own, ...fromSchema])];
}

export function allChoices(pageKey) {
  const scope = scopeTheme(pageKey);
  const out = [];
  for (const a of editorState.schema.actions || []) {
    if (scope && a.theme !== scope && a.theme !== 'system') continue;
    out.push({ ...a, label: a.title });
  }
  for (const a of editorState.schema.system_actions || []) out.push({ ...a, label: a.title });
  return out;
}

export function findActionSpec(moduleKey, verb, target) {
  const all = [...(editorState.schema.actions || []), ...(editorState.schema.system_actions || [])];
  return all.find((a) => a.module_key === moduleKey && a.verb === verb && (a.target || '') === (target || '')) || null;
}

export function genActionRefFromChoice(choice, existingKey = null) {
  return {
    key: existingKey || randomKey('x'),
    module_key: choice.module_key || 'system',
    verb: choice.verb,
    target: choice.target || '',
    params: choice.default_params && typeof choice.default_params === 'object' ? JSON.parse(JSON.stringify(choice.default_params)) : {},
    confirm: false,
  };
}

export function assignAction(node, ref) {
  if (!node || !editorState.doc) return;
  if (node.action_key && node.action_key !== ref?.key) {
    const stillUsed = editorState.doc.nodes.some((n) => n !== node && n.action_key === node.action_key);
    if (!stillUsed) delete editorState.doc.actions[node.action_key];
  }
  if (!ref) { node.action_key = null; return; }
  editorState.doc.actions[ref.key] = ref;
  node.action_key = ref.key;
}

export function clearNodeAction(node) {
  if (!node) return;
  if (node.action_key) {
    const stillUsed = editorState.doc.nodes.some((n) => n !== node && n.action_key === node.action_key);
    if (!stillUsed) delete editorState.doc.actions[node.action_key];
  }
  node.action_key = null;
}

export function nextPosition(pageKey, { slot = null, order = null, afterNodeKey = null, newRow = false } = {}) {
  const siblings = childrenOf(pageKey);
  if (afterNodeKey) {
    const idx = siblings.findIndex((n) => n.node_key === afterNodeKey);
    if (idx >= 0) {
      const after = siblings[idx];
      if (newRow) return { slot: (Number(after.slot) || 0) + 1, order: 10 };
      const sameRow = siblings.filter((n) => Number(n.slot) === Number(after.slot));
      const maxOrder = Math.max(0, ...sameRow.map((n) => Number(n.order) || 0));
      return { slot: Number(after.slot) || 0, order: maxOrder + 10 };
    }
  }
  if (slot != null && order != null) return { slot: Number(slot), order: Number(order) };
  const maxSlot = Math.max(-1, ...siblings.map((n) => Number(n.slot) || 0));
  const last = siblings.filter((n) => (Number(n.slot) || 0) === maxSlot);
  if (siblings.length && !newRow) {
    return { slot: maxSlot, order: Math.max(0, ...last.map((n) => Number(n.order) || 0)) + 10 };
  }
  return { slot: maxSlot + 1, order: 10 };
}

export function addNode(pageKey, opts = {}) {
  const doc = ensureDoc();
  ensurePage(doc, pageKey);
  const pos = opts.position || nextPosition(pageKey, opts);
  const node = {
    node_key: randomKey('n'),
    page_key: pageKey,
    slot: pos.slot,
    order: pos.order,
    label: opts.label || '',
    icon: opts.icon || '',
    trigger: opts.trigger || 'inline',
    action_key: null,
    style: opts.style || {},
    rule: opts.rule || null,
    enabled: opts.enabled !== false,
  };
  doc.nodes.push(node);
  if (opts.ref) assignAction(node, opts.ref);
  return node;
}

export function removeNode(nodeKey) {
  const doc = ensureDoc();
  const doomed = new Set([nodeKey]);
  let changed = true;
  while (changed) {
    changed = false;
    for (const n of doc.nodes) {
      const parentKey = nodeKeyOfPage(n.page_key);
      if (parentKey && doomed.has(parentKey) && !doomed.has(n.node_key)) {
        doomed.add(n.node_key); changed = true;
      }
    }
  }
  const usedActions = new Set(doc.nodes.filter((n) => !doomed.has(n.node_key)).map((n) => n.action_key).filter(Boolean));
  for (const n of doc.nodes) {
    if (doomed.has(n.node_key) && n.action_key && !usedActions.has(n.action_key)) delete doc.actions[n.action_key];
  }
  doc.nodes = doc.nodes.filter((n) => !doomed.has(n.node_key));
  for (const k of [...doomed]) {
    delete doc.pages[internalPageKey(k)];
    if (editorState.pageKey === internalPageKey(k)) editorState.pageKey = 'root';
    if (editorState.selectedNodeKey === k) editorState.selectedNodeKey = null;
  }
}

export function duplicateNode(nodeKey, opts = {}) {
  const doc = ensureDoc();
  const src = nodeByKey(nodeKey);
  if (!src) return null;
  const cloneInto = (source, pageKey, pos) => {
    const node = addNode(pageKey, {
      ...pos,
      enabled: source.enabled !== false,
      label: source.label, icon: source.icon, trigger: source.trigger,
      style: JSON.parse(JSON.stringify(source.style || {})),
      rule: source.rule ? JSON.parse(JSON.stringify(source.rule)) : null,
    });
    const action = nodeAction(source);
    if (action) {
      const ref = { ...JSON.parse(JSON.stringify(action)), key: randomKey('x') };
      assignAction(node, ref);
    }
    const oldPk = internalPageKey(source.node_key);
    const newPk = internalPageKey(node.node_key);
    if (doc.pages[oldPk]) {
      doc.pages[newPk] = JSON.parse(JSON.stringify(doc.pages[oldPk]));
      doc.pages[newPk].page_key = newPk;
      for (const child of childrenOf(oldPk)) {
        cloneInto(child, newPk, { position: { slot: Number(child.slot) || 0, order: Number(child.order) || 0 } });
      }
    }
    return node;
  };
  return cloneInto(src, src.page_key, opts);
}

export function convertToContainer(node) {
  const doc = ensureDoc();
  const action = nodeAction(node);
  const inherited = scopeTheme(node.page_key);
  const openedTheme = action?.module_key ? moduleTheme(action.module_key) : inherited;
  clearNodeAction(node);
  const pk = internalPageKey(node.node_key);
  const page = ensurePage(doc, pk, node.label || '内部页');
  if (!page.scope_theme) page.scope_theme = openedTheme || null;
  return pk;
}

export function pathTrail(pageKey) {
  const trail = [];
  let cur = pageKey || 'root';
  let guard = 0;
  while (cur && cur !== 'root' && guard < 16) {
    const ownerKey = nodeKeyOfPage(cur);
    const owner = ownerKey ? nodeByKey(ownerKey) : null;
    if (owner) trail.unshift(owner);
    cur = owner?.page_key || 'root';
    guard += 1;
  }
  return trail;
}

export function previewTarget() {
  return { page_key: editorState.pageKey || 'root' };
}

export async function refreshPreview() {
  const seq = (editorState.previewSeq = (editorState.previewSeq || 0) + 1);
  if (!editorState.bot || !editorState.hasMenu) {
    editorState.preview = null;
    editorState.onPreview?.();
    return;
  }
  const bot = editorState.bot;
  const target = previewTarget();
  const qs = new URLSearchParams({ bot, mode: editorState.previewMode || 'draft', uid: '0', name: '超级管理员' });
  if (target.node_key) qs.set('node_key', target.node_key);
  else if (target.page_key && target.page_key !== 'root') qs.set('page_key', target.page_key);
  try {
    const res = await api(`/api/admin/menu-preview?${qs.toString()}`);
    if (seq !== editorState.previewSeq || bot !== editorState.bot) return;
    editorState.preview = res.kind === 'root' ? res.root : res.page;
  } catch (e) {
    if (seq !== editorState.previewSeq || bot !== editorState.bot) return;
    editorState.preview = { text: `预览加载失败：${e?.message || e}`, rows: [] };
  }
  editorState.onPreview?.();
}

export async function saveNow() {
  if (!editorState.bot || !editorState.doc) return null;
  const doc = ensureDoc();
  editorState.saving = true;
  try {
    const res = await api(`/api/admin/bot-menu/${encodeURIComponent(editorState.bot)}/draft`, {
      method: 'POST', body: { doc },
    });
    editorState.hasMenu = true;
    editorState.lint = res.lint || null;
    editorState.onLint?.(editorState.lint);
    await refreshPreview();
    return res;
  } finally {
    editorState.saving = false;
    editorState.onSaved?.();
  }
}

export function scheduleSave() {
  if (editorState.saveTimer) clearTimeout(editorState.saveTimer);
  editorState.saveTimer = setTimeout(() => { saveNow().catch(() => {}); }, 320);
}

export function markChanged() {
  editorState.hasMenu = true;
  scheduleSave();
}

export function applyAutoFix() {
  const doc = ensureDoc();
  const changed = [];
  for (const n of doc.nodes) {
    if (hasChildren(n.node_key) && n.action_key) {
      clearNodeAction(n);
      changed.push(`已清除「${n.icon || ''}${n.label || '未命名'}」的执行动作`);
    }
  }
  for (const [pk, page] of Object.entries(doc.pages || {})) {
    if (pk === 'root') continue;
    const owner = nodeKeyOfPage(pk);
    if (!owner || !nodeByKey(owner)) continue;
    const nodes = childrenOf(pk);
    if (!nodes.length) continue;
    const hasExit = nodes.some((n) => ['nav_back', 'nav_home'].includes(nodeAction(n)?.verb));
    if (!hasExit && nodeDepth(owner) < 3) {
      const ref = genActionRefFromChoice({ module_key: 'system', verb: 'nav_home', target: '' });
      addNode(pk, { label: '返回首页', icon: '🏠', ref, position: { slot: Math.max(0, ...nodes.map((n) => Number(n.slot) || 0)) + 1, order: 10 } });
      changed.push(`已为「${page.title || '内部页'}」补上返回首页按钮`);
    }
  }
  return changed;
}

export async function publishMenu(note = '') {
  const doc = ensureDoc();
  return api(`/api/admin/bot-menu/${encodeURIComponent(editorState.bot)}/publish`, {
    method: 'POST', body: { doc, note },
  });
}

export async function rollbackMenu(versionNo, note = '') {
  const res = await api(`/api/admin/bot-menu/${encodeURIComponent(editorState.bot)}/rollback`, {
    method: 'POST', body: { version_no: Number(versionNo), note },
  });
  if (res.draft_doc) editorState.doc = ensureDocShape(res.draft_doc);
  await refreshPreview();
  return res;
}

export function treeRoot() {
  return childrenOf('root');
}
