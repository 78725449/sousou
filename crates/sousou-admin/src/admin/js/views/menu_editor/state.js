import { api } from '../../core.js';

const B62 = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz';

function randomId(prefix) {
  const bytes = new Uint8Array(10);
  if (globalThis.crypto?.getRandomValues) crypto.getRandomValues(bytes);
  else for (let i = 0; i < bytes.length; i += 1) bytes[i] = Math.floor(Math.random() * 256);
  let out = prefix;
  for (let i = 0; i < bytes.length; i += 1) out += B62[bytes[i] % B62.length];
  return out;
}

const EMPTY_LINT = { ok: true, errors: [], warnings: [] };

function menuIdOf() {
  const id = editorState.menuId;
  if (id == null || id === '') return null;
  const num = Number(id);
  return Number.isFinite(num) && num > 0 ? num : null;
}

function clearSelection() {
  editorState.activeMenu = null;
  editorState.doc = null;
  editorState.hasMenu = false;
  editorState.publishedRevision = null;
  editorState.revisions = [];
  editorState.boundBots = [];
  editorState.affectedBots = [];
  editorState.lint = { ...EMPTY_LINT, errors: [], warnings: [] };
  editorState.menuName = '';
  editorState.currentPageId = null;
  editorState.selectedButtonId = null;
  editorState.expandedPaths = {};
  editorState.searchPreview = null;
  editorState.preview = null;
  editorState.previewForPageId = null;
  editorState.docVersion = 0;
}

export const editorState = {
  data: { brand: { name: '', official_channel: '', menu_button: '' }, menu_button_text: '' },
  doc: null,
  catalog: { entrypoints: [], actions: [], variables: [] },
  schema: { body_vars: { config: [] }, input_field_placeholder: '' },
  // 菜单 = 品牌：一个菜单就是一个品牌；选择器显示 menus[].brand_name
  menus: [],
  menuId: null,
  menuName: '',
  activeMenu: null,
  boundBots: [],
  affectedBots: [],
  phoneScreen: 'desktop',
  creatingMenu: false,
  brandDraft: null,
  hasMenu: false,
  publishedRevision: null,
  revisions: [],
  channelTab: 'bot',
  command: 'start',
  expandedPaths: {},
  currentPageId: null,
  selectedButtonId: null,
  previewForPageId: null,
  docVersion: 0,
  previewMode: 'draft',
  previewUid: 0,
  previewName: '普通用户',
  preview: null,
  searchPreview: null,
  previewSeq: 0,
  profileOpen: false,
  profileData: null,
  menuButtonOpen: false,
  lint: { ok: true, errors: [], warnings: [] },
  saving: false,
  saveTimer: null,
  onPreview: null,
  onLint: null,
  onSaved: null,
};

export function emptyDoc() {
  return { schema_version: 5, start_hint_text: '', pages: {}, buttons: [] };
}

function normalizeDoc(input) {
  const src = input && typeof input === 'object' ? input : emptyDoc();
  if (Number(src.schema_version) !== 5) return null;
  const doc = {
    schema_version: 5,
    start_hint_text: typeof src.start_hint_text === 'string' ? src.start_hint_text : '',
    pages: {},
    buttons: [],
  };
  for (const [id, raw] of Object.entries(src.pages || {})) {
    if (!raw || typeof raw !== 'object') continue;
    doc.pages[id] = {
      title: typeof raw.title === 'string' ? raw.title : '',
      body_template: typeof raw.body_template === 'string' ? raw.body_template : '',
      inserted_variables: Array.isArray(raw.inserted_variables) ? [...new Set(raw.inserted_variables.map(String))] : [],
      enabled: raw.enabled !== false,
    };
  }
  const seen = new Set();
  for (const raw of Array.isArray(src.buttons) ? src.buttons : []) {
    if (!raw || !raw.id || seen.has(raw.id)) continue;
    seen.add(raw.id);
    const b = raw.binding && typeof raw.binding === 'object' ? raw.binding : { kind: 'unbound' };
    let binding = { kind: 'unbound' };
    if (b.kind === 'page' && b.page_id) binding = { kind: 'page', page_id: String(b.page_id) };
    else if (b.kind === 'action' && b.action_id) binding = { kind: 'action', action_id: String(b.action_id) };
    else if (b.kind === 'url') binding = { kind: 'url', url: String(b.url || '') };
    else if (b.kind === 'variable' && b.variable_key && b.template_key) {
      binding = { kind: 'variable', variable_key: String(b.variable_key), template_key: String(b.template_key) };
    }
    doc.buttons.push({
      id: String(raw.id), page_id: String(raw.page_id || ''), label: String(raw.label || ''),
      icon: String(raw.icon || ''), slot: Number.isFinite(Number(raw.slot)) ? Math.trunc(Number(raw.slot)) : 0,
      order: Number.isFinite(Number(raw.order)) ? Math.trunc(Number(raw.order)) : 0,
      enabled: raw.enabled !== false,
      style: raw.style && typeof raw.style === 'object' ? raw.style : {},
      rule: raw.rule ?? null,
      binding,
    });
  }
  return doc;
}

export function pageById(id) { return editorState.doc?.pages?.[id] || null; }
export function buttonById(id) { return (editorState.doc?.buttons || []).find((b) => b.id === id) || null; }

export function buttonsOfPage(pageId) {
  return (editorState.doc?.buttons || [])
    .filter((b) => b.page_id === pageId)
    .sort((a, b) => (a.slot - b.slot) || (a.order - b.order) || a.id.localeCompare(b.id));
}

function normalizePageOrder(pageId) {
  const rows = new Map();
  for (const b of buttonsOfPage(pageId)) {
    if (!rows.has(b.slot)) rows.set(b.slot, []);
    rows.get(b.slot).push(b);
  }
  for (const list of rows.values()) list.forEach((b, i) => { b.order = i; });
}

function scopeForChannel(channel) {
  if (channel === 'channel') return 'channel';
  if (channel === 'group') return 'group';
  return 'bot';
}

export function commandsForChannel(channel) {
  const scope = scopeForChannel(channel);
  return (editorState.catalog.entrypoints || [])
    .filter((e) => e.kind === 'menu' && e.scope === scope)
    .sort((a, b) => (a.order || 0) - (b.order || 0) || a.command.localeCompare(b.command));
}

function entryForCommand(command, channel = editorState.channelTab) {
  const name = String(command || '').replace(/^\//, '').toLowerCase();
  return commandsForChannel(channel).find((e) => e.command === name) || null;
}

export function commandPageId(command, channel = editorState.channelTab) {
  const entry = entryForCommand(command, channel);
  return entry?.target?.kind === 'page' ? entry.target.page_id : null;
}

export function allPages() {
  return Object.entries(editorState.doc?.pages || {}).map(([id, page]) => ({ id, ...page }));
}

export function pageLabel(pageId) {
  const page = pageById(pageId);
  if (!page) return pageId || '';
  return page.title?.trim() || pageId;
}

export function variableByKey(key) { return (editorState.catalog.variables || []).find((v) => v.key === key) || null; }
export function variableTemplates(key) { return variableByKey(key)?.templates || []; }
export function templateTitle(variableKey, templateKey) {
  const t = variableTemplates(variableKey).find((x) => x.key === templateKey);
  return t?.title || templateKey || variableKey;
}

export function labelOfButton(b) {
  const raw = String(b?.label || '').trim();
  return raw || '未命名';
}

export function bindingPrefix(binding) {
  switch (binding?.kind) {
    case 'page': return '页面·';
    case 'action': return '动作·';
    case 'variable': return '变量·';
    case 'url': return '链接·';
    default: return '按钮·';
  }
}

export function branchIsOpen(key) {
  return Object.values(editorState.expandedPaths || {}).some((path) => Array.isArray(path) && path.includes(key));
}

export function setBranchPath(commandKey, fullPath, open) {
  if (!editorState.expandedPaths) editorState.expandedPaths = {};
  if (!open) {
    const cur = editorState.expandedPaths[commandKey] || [];
    const leaf = fullPath[fullPath.length - 1];
    const idx = cur.indexOf(leaf);
    editorState.expandedPaths[commandKey] = idx >= 0 ? cur.slice(0, idx) : cur.filter((k) => !fullPath.includes(k));
  } else {
    editorState.expandedPaths[commandKey] = [...fullPath];
  }
}

function currentCommandKey() {
  return `cmd:${editorState.channelTab}:${editorState.command}`;
}

function findPagePath(rootId, targetId) {
  if (!rootId || !targetId || !pageById(rootId) || !pageById(targetId)) return null;
  if (rootId === targetId) return { pagePath: [rootId], branchKeys: [] };
  const queue = [[rootId, [rootId], []]];
  const seen = new Set([rootId]);
  while (queue.length) {
    const [pageId, pagePath, branches] = queue.shift();
    for (const edge of buttonsOfPage(pageId)) {
      if (edge.binding?.kind !== 'page') continue;
      const target = edge.binding.page_id;
      if (!target || seen.has(target) || !pageById(target)) continue;
      const branchKey = `btn:${edge.id}@${pagePath.join('/')}`;
      const nextBranches = [...branches, branchKey];
      if (target === targetId) return { pagePath: [...pagePath, target], branchKeys: nextBranches };
      seen.add(target);
      queue.push([target, [...pagePath, target], nextBranches]);
    }
  }
  return null;
}

function expandPagePath(pageId) {
  if (!pageId || !pageById(pageId)) return false;
  const cmdKey = currentCommandKey();
  const rootId = commandPageId(editorState.command, editorState.channelTab);
  const path = findPagePath(rootId, pageId);
  if (!path) return false;
  editorState.expandedPaths = { ...(editorState.expandedPaths || {}), [cmdKey]: [cmdKey, ...path.branchKeys] };
  return true;
}

export function navigateToPage(pageId, opts = {}) {
  editorState.searchPreview = null;
  const id = pageId && pageById(pageId) ? pageId : null;
  editorState.currentPageId = id;
  editorState.selectedButtonId = null;
  if (!id) return null;
  if (opts.command) {
    editorState.command = String(opts.command).replace(/^\//, '').toLowerCase();
  } else if (opts.switchCommand !== false) {
    const owner = ownerCommandOfPage(id);
    if (owner) { editorState.channelTab = owner.channel; editorState.command = owner.command; }
  }
  if (opts.expand !== false) expandPagePath(id);
  return id;
}

export function selectCommandPage(command, opts = {}) {
  const ch = opts.channel || editorState.channelTab;
  editorState.searchPreview = null;
  if (ch !== editorState.channelTab) {
    editorState.channelTab = ch;
    editorState.expandedPaths = {};
  }
  editorState.command = String(command || '').replace(/^\//, '').toLowerCase();
  const pageId = commandPageId(editorState.command, editorState.channelTab);
  if (pageId && pageById(pageId)) {
    editorState.currentPageId = pageId;
    editorState.selectedButtonId = null;
    if (opts.expand) {
      const cmdKey = currentCommandKey();
      editorState.expandedPaths = { ...(editorState.expandedPaths || {}), [cmdKey]: [cmdKey] };
    }
    return pageId;
  }
  editorState.currentPageId = null;
  editorState.selectedButtonId = null;
  return null;
}

export function selectButton(buttonId) {
  editorState.searchPreview = null;
  const b = buttonById(buttonId);
  if (!b) return;
  editorState.selectedButtonId = b.id;
  editorState.currentPageId = b.page_id;
  const owner = ownerCommandOfPage(b.page_id);
  if (owner) { editorState.channelTab = owner.channel; editorState.command = owner.command; }
  expandPagePath(b.page_id);
}

export function deriveView() {
  const currentPageId = editorState.currentPageId;
  const rawPage = currentPageId ? pageById(currentPageId) : null;
  const selectedButton = editorState.selectedButtonId ? buttonById(editorState.selectedButtonId) : null;
  return {
    currentPageId: rawPage ? currentPageId : null,
    currentPage: rawPage ? { id: currentPageId, ...rawPage } : null,
    currentButtons: rawPage ? buttonsOfPage(currentPageId) : [],
    selectedButtonId: selectedButton?.id || null,
    selectedButton,
    command: editorState.command,
    channel: editorState.channelTab,
  };
}

function ownerCommandOfPage(pageId) {
  for (const channel of ['bot', 'channel', 'group']) {
    const entry = commandsForChannel(channel).find((e) => e.target?.kind === 'page' && e.target.page_id === pageId);
    if (entry) return { command: entry.command, channel };
  }
  return null;
}

export function setChannel(channel) {
  editorState.searchPreview = null;
  editorState.channelTab = channel;
  editorState.expandedPaths = {};
  const cmds = commandsForChannel(channel);
  if (!cmds.some((c) => c.command === editorState.command)) {
    editorState.command = cmds[0]?.command || '';
  }
  selectCommandPage(editorState.command, { channel, expand: false });
}

export function createReplyPageForCommand(command = editorState.command) {
  const doc = editorState.doc || (editorState.doc = emptyDoc());
  const pageId = commandPageId(command);
  if (!pageId) return null;
  if (!doc.pages[pageId]) {
    const entry = entryForCommand(command);
    doc.pages[pageId] = { title: entry?.title || `/${command}`, body_template: '', inserted_variables: [], enabled: true };
    markChanged();
  }
  selectCommandPage(command, { expand: true });
  return doc.pages[pageId];
}

export function createButton(pageId, anchorId = null, binding = { kind: 'unbound' }) {
  const doc = editorState.doc || (editorState.doc = emptyDoc());
  if (!doc.pages[pageId]) return null;
  let slot = 0;
  if (anchorId) {
    const anchor = buttonById(anchorId);
    if (anchor && anchor.page_id === pageId) {
      slot = anchor.slot + 1;
      for (const b of doc.buttons) {
        if (b.page_id === pageId && b.slot >= slot) b.slot += 1;
      }
    } else {
      slot = Math.max(-1, ...buttonsOfPage(pageId).map((b) => b.slot)) + 1;
    }
  } else {
    slot = Math.max(-1, ...buttonsOfPage(pageId).map((b) => b.slot)) + 1;
  }
  const b = {
    id: randomId('btn:'), page_id: pageId, label: '新按钮', icon: '', slot, order: 0,
    enabled: true, style: {}, rule: null, binding: { ...binding },
  };
  doc.buttons.push(b);
  normalizePageOrder(pageId);
  selectButton(b.id);
  markChanged();
  return b;
}

export function createVariableButton(pageId, variableKey, templateKey, anchorId = null) {
  return createButton(pageId, anchorId, { kind: 'variable', variable_key: variableKey, template_key: templateKey });
}

export function createPageFromButton(buttonId) {
  const b = buttonById(buttonId);
  if (!b) return null;
  const doc = editorState.doc;
  const id = randomId('page:');
  doc.pages[id] = {
    title: String(b.label || '页面').trim() || '页面',
    body_template: '', inserted_variables: [], enabled: true,
  };
  b.binding = { kind: 'page', page_id: id };
  markChanged();
  return id;
}

export function duplicateButton(buttonId) {
  const doc = editorState.doc;
  const src = buttonById(buttonId);
  if (!doc || !src) return null;
  const slot = src.slot + 1;
  for (const b of doc.buttons) if (b.page_id === src.page_id && b.slot >= slot) b.slot += 1;
  const copy = {
    ...JSON.parse(JSON.stringify(src)), id: randomId('btn:'), slot, order: 0,
    label: `${src.label} 副本`,
  };
  doc.buttons.push(copy);
  normalizePageOrder(src.page_id);
  selectButton(copy.id);
  markChanged();
  return copy;
}

export function removeButton(buttonId) {
  const doc = editorState.doc;
  const b = buttonById(buttonId);
  if (!doc || !b) return;
  doc.buttons = doc.buttons.filter((x) => x.id !== buttonId);
  normalizePageOrder(b.page_id);
  if (editorState.selectedButtonId === buttonId) {
    editorState.selectedButtonId = null;
    editorState.currentPageId = b.page_id;
  }
  markChanged();
}

export function toggleHidden(buttonId) {
  const b = buttonById(buttonId);
  if (!b) return;
  b.enabled = b.enabled === false;
  markChanged();
}

export function moveButton(buttonId, targetId, placement = 'after') {
  const doc = editorState.doc;
  const src = buttonById(buttonId);
  const target = buttonById(targetId);
  if (!doc || !src || !target || src.id === target.id || src.page_id !== target.page_id) return;
  src.slot = target.slot;
  src.order = target.order + (placement === 'before' ? -0.5 : 0.5);
  normalizePageOrder(src.page_id);
  markChanged();
}

export function setButtonLabel(buttonId, label) {
  const b = buttonById(buttonId);
  if (!b) return;
  b.label = label;
  markChanged();
}

export function setButtonBinding(buttonId, binding) {
  const b = buttonById(buttonId);
  if (!b) return;
  b.binding = binding;
  if (binding.kind === 'page' && binding.page_id) {
    // initial page name inherited from button label at creation time; do not rename existing target
  }
  markChanged();
}

export function setPageTitle(pageId, title) {
  const page = pageById(pageId);
  if (page) { page.title = title; markChanged(); }
}

export function setPageBody(pageId, body) {
  const page = pageById(pageId);
  if (!page) return;
  page.body_template = body;
  syncInsertedVariables(pageId, body);
  markChanged();
}

function syncInsertedVariables(pageId, body) {
  const page = pageById(pageId);
  if (!page) return;
  const known = new Set((editorState.catalog.variables || []).map((v) => v.key));
  const re = /\{([^{}\n]{1,32})\}/g;
  let m;
  while ((m = re.exec(String(body || '')))) {
    const key = m[1].trim();
    if (known.has(key) && !page.inserted_variables.includes(key)) page.inserted_variables.push(key);
  }
}

export function addInsertedVariable(pageId, key) {
  const page = pageById(pageId);
  if (!page) return;
  if (!page.inserted_variables.includes(key)) page.inserted_variables.push(key);
  markChanged();
}

export function removeInsertedVariable(pageId, key) {
  const page = pageById(pageId);
  if (!page) return;
  page.inserted_variables = page.inserted_variables.filter((k) => k !== key);
  markChanged();
}


export function menuById(id) {
  const num = Number(id);
  if (!Number.isFinite(num)) return null;
  return (editorState.menus || []).find((m) => Number(m.id) === num) || null;
}

/**
 * 当前品牌表单草稿。
 * 新建菜单（creatingMenu）时取用户输入；已有菜单时取已保存的菜单品牌字段。
 */
export function brandDraftOf() {
  if (editorState.creatingMenu) {
    return {
      brand_name: editorState.brandDraft?.brand_name || '',
      official_channel: editorState.brandDraft?.official_channel || '',
      menu_button: editorState.brandDraft?.menu_button || '',
    };
  }
  if (editorState.brandDraft) return editorState.brandDraft;
  const menu = editorState.activeMenu?.menu || menuById(editorState.menuId) || {};
  const b = editorState.data?.brand || {};
  return {
    brand_name: menu.brand_name || b.name || editorState.menuName || '',
    official_channel: menu.official_channel ?? b.official_channel ?? '',
    menu_button: menu.menu_button || b.menu_button || '',
  };
}

/** 编辑品牌表单字段（只写草稿，不发请求）。 */
export function setBrandDraft(patch = {}) {
  const cur = brandDraftOf();
  editorState.brandDraft = { ...cur, ...patch };
  return editorState.brandDraft;
}

/** 进入「新建菜单」：不弹窗，直接切到 profile 屏 + 空白品牌表单。 */
export function startCreatingMenu() {
  editorState.creatingMenu = true;
  editorState.menuId = null;
  editorState.hasMenu = false;
  editorState.menuName = '';
  editorState.activeMenu = null;
  editorState.brandDraft = { brand_name: '', official_channel: '', menu_button: '' };
  clearSelection();
  editorState.phoneScreen = 'profile';
}

/** 清空选择：回到桌面屏（壁纸 + Telegram 图标），左树 / 右面板空态。 */
export function clearMenuSelection() {
  editorState.menuId = null;
  editorState.creatingMenu = false;
  editorState.brandDraft = null;
  clearSelection();
  editorState.phoneScreen = 'desktop';
}

export async function loadMenus() {
  const res = await api('/api/admin/menus');
  editorState.menus = Array.isArray(res?.menus) ? res.menus : [];
  if (res?.brand) editorState.data = { ...(editorState.data || {}), brand: res.brand };
  return editorState.menus;
}

export async function selectMenu(menuId) {
  if (menuId == null || menuId === '') {
    clearMenuSelection();
    return null;
  }
  // 切菜单前先落盘未保存改动，避免切换后草稿丢失
  await flushPendingSave().catch(() => {});
  const res = await api(`/api/admin/menus/${encodeURIComponent(menuId)}`);
  editorState.menuId = Number(menuId);
  editorState.creatingMenu = false;
  editorState.brandDraft = null;
  editorState.activeMenu = res;
  editorState.hasMenu = Boolean(res?.has_menu);
  editorState.publishedRevision = res?.published_revision ?? res?.menu?.published_revision ?? null;
  editorState.revisions = Array.isArray(res?.revisions) ? res.revisions : [];
  editorState.catalog = res?.catalog || { entrypoints: [], actions: [], variables: [] };
  editorState.schema = res?.schema || editorState.schema;
  editorState.lint = res?.lint || { ok: true, errors: [], warnings: [] };
  editorState.boundBots = Array.isArray(res?.bound_bots) ? res.bound_bots : [];
  editorState.affectedBots = Array.isArray(res?.affected_bots) ? res.affected_bots : [];
  editorState.menuName = res?.menu?.brand_name || res?.brand?.name || '';
  editorState.data = {
    ...(editorState.data || {}),
    brand: res?.brand || editorState.data?.brand || { name: '', official_channel: '', menu_button: '' },
    menu_button_text: res?.menu_button_text || '',
    menu: res?.menu || null,
  };
  editorState.doc = normalizeDoc(res?.has_menu ? res.draft_doc : null);
  editorState.expandedPaths = {};
  editorState.searchPreview = null;
  editorState.preview = null;
  editorState.previewForPageId = null;
  editorState.docVersion = 0;
  editorState.currentPageId = null;
  editorState.selectedButtonId = null;
  const commands = commandsForChannel(editorState.channelTab);
  if (!commands.some((c) => c.command === editorState.command)) editorState.command = commands[0]?.command || '';
  selectCommandPage(editorState.command, { channel: editorState.channelTab, expand: false });
  // 选中品牌 → 主页 / 头像页
  editorState.phoneScreen = 'profile';
  return res;
}

export async function loadBotMenu(menuId = null) {
  await loadsGlobalMenusIfNeeded();
  let id = menuId;
  if (id == null || id === '') {
    if (editorState.menuId == null || editorState.menuId === '') id = editorState.menus[0]?.id ?? null;
    else id = editorState.menuId;
  }
  if (id == null || id === '') {
    clearMenuSelection();
    return null;
  }
  return selectMenu(id);
}

let menusLoadedOnce = false;
async function loadsGlobalMenusIfNeeded() {
  if (!menusLoadedOnce) {
    try { await loadMenus(); menusLoadedOnce = true; } catch (_) { /* 加载失败留给调用方处理 */ }
  }
  if (!editorState.menus.length) { try { await loadMenus(); } catch (_) { /* ignore */ } }
}

export async function refreshPreview() {
  const seq = (editorState.previewSeq = (editorState.previewSeq || 0) + 1);
  const pageId = editorState.currentPageId || null;
  const menuId = menuIdOf();
  if (!menuId || !editorState.hasMenu || !pageId || editorState.lint?.ok === false) {
    editorState.preview = null;
    editorState.previewForPageId = null;
    editorState.onPreview?.();
    return;
  }
  const qs = new URLSearchParams({
    menu_id: String(menuId), mode: editorState.previewMode || 'draft', uid: String(editorState.previewUid || 0),
    name: editorState.previewName || '普通用户', page_id: pageId,
  });
  try {
    const res = await api(`/api/admin/menu-preview?${qs.toString()}`);
    if (seq !== editorState.previewSeq || menuId !== menuIdOf() || editorState.currentPageId !== pageId) return;
    editorState.preview = res.kind === 'page' ? res.page : null;
    editorState.previewForPageId = editorState.preview ? pageId : null;
  } catch {
    if (seq !== editorState.previewSeq || menuId !== menuIdOf() || editorState.currentPageId !== pageId) return;
    editorState.preview = null;
    editorState.previewForPageId = null;
  }
  editorState.onPreview?.();
}

/** 把 Telegram 富文本（<b>/<i>/<br>…）剥成纯文本：不用 innerHTML（Trusted Types 严格 CSP 下会被拦）。 */
function previewPlainText(raw) {
  if (!raw) return '';
  const text = String(raw)
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<[^>]*>/g, '')
    .replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"')
    .replace(/&#39;|&#x27;/g, "'").replace(/&amp;/g, '&');
  return text.replace(/\s+/g, ' ').trim();
}

export async function previewAction(actionId, opts = {}) {
  const menuId = menuIdOf();
  if (!menuId) return { kind: 'none', text: '' };
  const pageId = opts.pageId || editorState.currentPageId || null;
  const qs = new URLSearchParams({
    menu_id: String(menuId), mode: editorState.previewMode || 'draft',
    uid: String(editorState.previewUid || 0), name: editorState.previewName || '普通用户',
    action: actionId,
  });
  if (pageId) qs.set('page_id', pageId);
  if (opts.regionKey) qs.set('region_key', opts.regionKey);
  if (opts.inputs && Object.keys(opts.inputs).length) qs.set('inputs', JSON.stringify(opts.inputs));
  try {
    const res = await api(`/api/admin/menu-preview?${qs.toString()}`);
    const kind = res.kind || 'none';
    const out = {
      kind, page: res.page || null, text: previewPlainText(res.text || ''),
      toast: previewPlainText(res.toast || ''), cancelLabel: res.cancel_label || '',
      scope: res.scope || '', regionKey: res.region_key || '', inputs: res.inputs || {},
    };
    if ((kind === 'page' || kind === 'refresh') && res.page) {
      editorState.preview = res.page;
      editorState.previewForPageId = editorState.currentPageId;
      editorState.onPreview?.();
    }
    return out;
  } catch (e) {
    return { kind: 'none', text: `预览暂时不可用：${e?.message || e}` };
  }
}

export async function previewContinuation(regionKey, inputs) {
  const pageId = editorState.currentPageId || null;
  const menuId = menuIdOf();
  if (!menuId || !pageId || !regionKey) return null;
  const runtimeInputs = { [regionKey]: inputs || {} };
  const qs = new URLSearchParams({
    menu_id: String(menuId), mode: editorState.previewMode || 'draft',
    uid: String(editorState.previewUid || 0), name: editorState.previewName || '普通用户',
    page_id: pageId, runtime_inputs: JSON.stringify(runtimeInputs),
  });
  try {
    const res = await api(`/api/admin/menu-preview?${qs.toString()}`);
    if (res.kind === 'page' && res.page) {
      editorState.preview = res.page;
      editorState.previewForPageId = pageId;
      editorState.onPreview?.();
      return res.page;
    }
  } catch { /* fall through */ }
  return null;
}

export async function simulateSearch(text) {
  if (!text.trim()) return { text: '', page: null };
  try {
    const res = await api('/api/admin/bot-simulate', {
      method: 'POST',
      body: {
        text, uid: editorState.previewUid || 0, name: editorState.previewName || '普通用户',
        menu_id: menuIdOf(),
      },
    });
    editorState.searchPreview = { text, page: res?.page || null };
    return editorState.searchPreview;
  } catch (e) {
    editorState.searchPreview = { text, page: null, error: e?.message || String(e) };
    return editorState.searchPreview;
  }
}

async function saveNow() {
  const menuId = menuIdOf();
  if (!menuId || !editorState.doc) return null;
  const sentVersion = editorState.docVersion || 0;
  const sendingMenuId = menuId;
  const sendingDoc = editorState.doc;
  editorState.saving = true;
  try {
    const res = await api(`/api/admin/menus/${encodeURIComponent(menuId)}/draft`, {
      method: 'POST', body: { doc: sendingDoc },
    });
    // 保存期间已切走菜单：丢弃这次结果，不要污染新菜单的状态
    if (menuIdOf() !== sendingMenuId) return res;
    editorState.hasMenu = true;
    if ((editorState.docVersion || 0) === sentVersion) {
      editorState.doc = normalizeDoc(res.draft_doc) || editorState.doc;
      editorState.lint = res.lint || { ok: true, errors: [], warnings: [] };
      editorState.onLint?.(editorState.lint);
      await refreshPreview();
    } else {
      editorState.lint = res.lint || editorState.lint;
      editorState.onLint?.(editorState.lint);
      scheduleSave();
    }
    return res;
  } finally {
    editorState.saving = false;
    editorState.onSaved?.();
  }
}

function scheduleSave() {
  if (editorState.saveTimer) clearTimeout(editorState.saveTimer);
  editorState.saveTimer = setTimeout(() => { saveNow().catch(() => {}); }, 380);
}

export function markChanged() {
  editorState.hasMenu = true;
  editorState.docVersion = (editorState.docVersion || 0) + 1;
  editorState.preview = null;
  editorState.previewForPageId = null;
  scheduleSave();
}

export async function flushPendingSave() {
  if (editorState.saveTimer) { clearTimeout(editorState.saveTimer); editorState.saveTimer = null; }
  return saveNow();
}

export async function publishMenu(note = '') {
  await flushPendingSave().catch(() => {});
  const menuId = menuIdOf();
  if (!menuId) throw new Error('尚未选择菜单');
  const res = await api(`/api/admin/menus/${encodeURIComponent(menuId)}/publish`, {
    method: 'POST', body: { doc: editorState.doc, note },
  });
  editorState.boundBots = Array.isArray(res?.bound_bots) ? res.bound_bots : editorState.boundBots;
  editorState.affectedBots = Array.isArray(res?.affected_bots) ? res.affected_bots : editorState.affectedBots;
  editorState.lint = res?.lint || editorState.lint;
  const versionNo = res?.revision?.version_no ?? res?.revision ?? null;
  if (versionNo != null) editorState.publishedRevision = versionNo;
  return res;
}

export async function rollbackMenu(versionNo, note = '') {
  const menuId = menuIdOf();
  if (!menuId) throw new Error('尚未选择菜单');
  const res = await api(`/api/admin/menus/${encodeURIComponent(menuId)}/rollback`, {
    method: 'POST', body: { version_no: Number(versionNo), note },
  });
  if (res?.draft_doc) editorState.doc = normalizeDoc(res.draft_doc);
  editorState.docVersion = 0;
  editorState.preview = null;
  editorState.previewForPageId = null;
  await refreshPreview();
  return res;
}

/** 新建菜单（= 新品牌）：成功后自动选中并回 BOT 页。 */
export async function createMenu({ brand_name, official_channel, menu_button } = {}) {
  const res = await api('/api/admin/menus', {
    method: 'POST',
    body: {
      brand_name: String(brand_name || '').trim(),
      official_channel: String(official_channel || '').trim(),
      menu_button: String(menu_button || '').trim(),
    },
  });
  const menu = res?.menu || null;
  menusLoadedOnce = false;
  await loadMenus();
  if (menu?.id != null) {
    await selectMenu(menu.id);
    editorState.phoneScreen = 'chat';
  }
  return menu;
}

/** 保存已有菜单的品牌字段（品牌名 = 菜单名 = 选择器显示名）。 */
export async function saveMenuBrand({ brand_name, official_channel, menu_button } = {}) {
  const menuId = menuIdOf();
  if (!menuId) throw new Error('尚未选择菜单');
  const res = await api(`/api/admin/menus/${encodeURIComponent(menuId)}/brand`, {
    method: 'POST',
    body: {
      brand_name: String(brand_name || '').trim(),
      official_channel: String(official_channel || '').trim(),
      menu_button: String(menu_button || '').trim(),
    },
  });
  const brand = res?.brand || res?.menu?.brand || null;
  if (brand) editorState.data = { ...(editorState.data || {}), brand };
  if (res?.menu_button_text) editorState.data = { ...(editorState.data || {}), menu_button_text: res.menu_button_text };
  if (res?.menu) {
    editorState.activeMenu = { ...(editorState.activeMenu || {}), menu: res.menu };
    editorState.menuName = res.menu.brand_name || editorState.menuName;
  }
  editorState.brandDraft = res?.menu
    ? {
      brand_name: res.menu.brand_name || '',
      official_channel: res.menu.official_channel ?? '',
      menu_button: res.menu.menu_button ?? '',
    }
    : null;
  await loadMenus();
  return res;
}

export function dynamicVarKeys() {
  return (editorState.catalog.variables || []).map((v) => v.key);
}
