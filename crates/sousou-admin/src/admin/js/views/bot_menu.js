// Bot ?????????? + ??????
import { $, api, applyBrandChrome, currentBrandState, errorMessage, formDialog, h, run, s, safeUrl, setBrandState, toast, uid } from '../core.js';

export const BOT_SCHEMA = {
  capabilities: [], builtin_pages: [], boards: [], actions: [],
  kinds: [], click_modes: [], special_kinds: [], brand: {}, bot_username: '',
  reply_keyboard: [], commands: [], input_field_placeholder: '🔍 输入关键词搜索...', menu_button_text: '',
  body_vars: { config: [], dynamic: [] }, body_templates: {},
};

export const BOT_BRAND_VARS = [
  { token: '{品牌}', raw: '{brand}', cls: 'var-brand', label: '品牌名' },
  { token: '{英文}', raw: '{latin}', cls: 'var-latin', label: '英文名' },
  { token: '{频道}', raw: '{channel}', cls: 'var-channel', label: '官方频道' },
  { token: '{备用}', raw: '{backup}', cls: 'var-backup', label: '备用号' },
];

export function botMenuLocalizeTokens(raw) {
  let out = String(raw == null ? '' : raw);
  for (const v of BOT_BRAND_VARS) out = out.split(v.raw).join(v.token);
  return out;
}

export const BOT_VISIBILITY = [
  ['all', '全部'],
  ['private', '仅私聊'],
];

export const botMenuDesigner = { path: [], selected: null, refText: '/start', menuButton: false };

export function botMenuLabel(it) {
  if (!it) return '';
  const icon = String(it.icon || '').trim();
  const label = String(it.label || '').trim();
  return icon ? `${icon} ${label}` : label;
}

export function botMenuFind(listKey, key) {
  return (BOT_SCHEMA[listKey] || []).find((it) => it.id === key || it.key === key || it.kind === key) || null;
}

export function botMenuKindLabel(kind) {
  if (kind === 'url' || kind === 'webapp') return '打开链接';
  const hit = botMenuFind('kinds', kind);
  return hit ? hit.title : (kind || '未知');
}

export function botMenuModeOf(node) {
  if (!node) return 'inline';
  if (node.kind === 'url' || node.kind === 'webapp') return 'url';
  return node.payload && node.payload.mode === 'new_message' ? 'new_message' : 'inline';
}

export function parseBotMenuTitle(raw) {
  const text = String(raw || '').trim();
  if (!text) return { icon: '', label: '' };
  const emojiRe = /^[\p{Extended_Pictographic}\p{Emoji_Presentation}\uFE0F\u200D]+$/u;
  const spaceAt = text.search(/\s/);
  if (spaceAt > 0) {
    const head = text.slice(0, spaceAt);
    const rest = text.slice(spaceAt).trim();
    if (rest && emojiRe.test(head)) return { icon: head, label: rest };
  }
  const prefix = text.match(/^([\p{Extended_Pictographic}\p{Emoji_Presentation}\uFE0F\u200D]+)(.+)$/u);
  if (prefix && prefix[2]) return { icon: prefix[1], label: prefix[2].trim() };
  return { icon: '', label: text };
}

export function botMenuPageSpec(page) {
  return (BOT_SCHEMA.builtin_pages || []).find((p) => p.key === page) || null;
}

export function botMenuPageLabel(page) {
  const hit = botMenuPageSpec(page);
  return hit ? hit.title : (page || '—');
}

export function botMenuBoardLabel(board) {
  const hit = botMenuFind('boards', board);
  return hit ? hit.title : (board || '—');
}

export function botMenuActionLabel(action) {
  const hit = botMenuFind('actions', action);
  return hit ? hit.title : (action || '—');
}

export function botMenuCapability(id) {
  return (BOT_SCHEMA.capabilities || []).find((c) => c.id === id) || null;
}

export function botMenuExpandBrand(raw, brand) {
  const b = brand || BOT_SCHEMA.brand || currentBrandState() || {};
  return String(raw == null ? '' : raw)
    .split('{brand}').join(b.name || '')
    .split('{品牌}').join(b.name || '')
    .split('{latin}').join(b.latin || '')
    .split('{英文}').join(b.latin || '')
    .split('{channel}').join(b.official_channel || '')
    .split('{频道}').join(b.official_channel || '')
    .split('{backup}').join(b.backup_bot || '')
    .split('{备用}').join(b.backup_bot || '');
}

export function botMenuPlainText(raw) {
  return String(raw || '')
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<[^>]+>/g, '');
}

/** 按 Telegram HTML 解析白名单把消息正文渲染成 DOM（加粗/斜体/等宽/链接），与 TG 实际显示一致。 */

export function decodeTelegramEntities(text) {
  return String(text == null ? '' : text)
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;|&#x27;/g, "'")
    .replace(/&amp;/g, '&');
}

export function renderTelegramHtml(container, raw) {
  const html = String(raw == null ? '' : raw).replace(/\r\n/g, '\n');
  const allowed = { b: 'strong', strong: 'strong', i: 'em', em: 'em', u: 'u', s: 's', strike: 's', del: 's', code: 'code', pre: 'pre', blockquote: 'blockquote', a: 'a' };
  const stack = [{ tag: '', el: container }];
  const cur = () => stack[stack.length - 1].el;
  const pushText = (txt) => { if (txt) cur().append(document.createTextNode(decodeTelegramEntities(txt))); };
  const re = /<(\/?)([a-zA-Z0-9]+)([^>]*)>/g;
  let last = 0;
  let m;
  while ((m = re.exec(html))) {
    pushText(html.slice(last, m.index));
    last = m.index + m[0].length;
    const closing = m[1] === '/';
    const tag = m[2].toLowerCase();
    if (tag === 'br') { cur().append(document.createTextNode('\n')); continue; }
    if (!allowed[tag]) { pushText(m[0]); continue; }
    if (!closing) {
      const el = document.createElement(allowed[tag]);
      if (tag === 'a') {
        const hm = /href\s*=\s*["']([^"']+)["']/i.exec(m[3] || '');
        const href = hm ? safeUrl(hm[1]) : null;
        if (href) {
          el.setAttribute('href', href);
          el.setAttribute('target', '_blank');
          el.setAttribute('rel', 'noopener noreferrer');
        }
      }
      cur().append(el);
      stack.push({ tag, el });
    } else {
      for (let i = stack.length - 1; i >= 1; i -= 1) {
        if (stack[i].tag === tag) { stack.length = i; break; }
      }
    }
  }
  pushText(html.slice(last));
  return container;
}

export function botMenuApiBody(node, patch = {}) {
  return {
    id: Number(node.id || 0),
    parent_id: node.parent_id == null || node.parent_id === '' ? null : Number(node.parent_id),
    slot: Number(node.slot || 0),
    sort: Number(node.sort || 0),
    label: node.label || '',
    icon: node.icon || '',
    body_text: node.body_text || '',
    kind: node.kind || 'submenu',
    payload: node.payload && typeof node.payload === 'object' ? node.payload : {},
    visibility: node.visibility || 'all',
    enabled: node.enabled !== false,
    ...patch,
  };
}

export function botMenuTargetSummary(node, childCount) {
  if (!node) return '';
  const p = node.payload && typeof node.payload === 'object' ? node.payload : {};
  switch (node.kind) {
    case 'builtin': return `内置页：${botMenuPageLabel(p.page)}`;
    case 'ranking_board': return `指定榜单：${botMenuBoardLabel(p.board)}`;
    case 'action': return `快捷动作：${botMenuActionLabel(p.action)}`;
    case 'capability': {
      const c = botMenuCapability(p.capability);
      const args = p.args ? ` · 参数 ${p.args}` : '';
      return `能力：${c ? c.title : (p.capability || '未选择')}${args}`;
    }
    case 'url':
    case 'webapp': return `${node.kind === 'webapp' ? 'WebApp' : '外链'}：${p.url || '—'}`;
    case 'submenu': return childCount ? `自定义子菜单 · ${childCount} 个子按钮` : '自定义子菜单 · 暂无子按钮';
    case 'hot_keywords': return '内置页：热搜榜';
    case 'category_list': return '内置页：发现更多';
    case 'ranking_index': return '内置页：排行榜总览';
    default: return botMenuKindLabel(node.kind);
  }
}

export function botMenuDefaultPayload(kind) {
  switch (kind) {
    case 'builtin': return { page: (BOT_SCHEMA.builtin_pages[0] || {}).key || 'me_overview' };
    case 'ranking_board': return { board: (BOT_SCHEMA.boards[0] || {}).key || 'newcomer' };
    case 'action': return { action: (BOT_SCHEMA.actions[0] || {}).id || 'add_to_group' };
    case 'capability': return { capability: 'hot.window', args: '' };
    case 'url':
    case 'webapp': return { url: '' };
    default: return {};
  }
}

export async function renderBots() {
  const [menuData, rootData, publicMenu, schemaData] = await Promise.all([
    api('/api/admin/menu-items'),
    api('/api/admin/menu-root').catch(() => ({ text: '' })),
    api('/api/menu').catch(() => ({ bot_username: null })),
    api('/api/admin/orchestration-schema').catch(() => ({})),
  ]);
  BOT_SCHEMA.capabilities = Array.isArray(schemaData.capabilities) ? schemaData.capabilities : [];
  BOT_SCHEMA.builtin_pages = Array.isArray(schemaData.builtin_pages) ? schemaData.builtin_pages : [];
  BOT_SCHEMA.boards = Array.isArray(schemaData.boards) ? schemaData.boards : [];
  BOT_SCHEMA.actions = Array.isArray(schemaData.actions) ? schemaData.actions : [];
  BOT_SCHEMA.kinds = Array.isArray(schemaData.kinds) ? schemaData.kinds : [];
  BOT_SCHEMA.click_modes = Array.isArray(schemaData.click_modes) ? schemaData.click_modes : [];
  BOT_SCHEMA.special_kinds = Array.isArray(schemaData.special_kinds) ? schemaData.special_kinds : [];
  BOT_SCHEMA.brand = schemaData.brand || { ...currentBrandState() };
  BOT_SCHEMA.bot_username = schemaData.bot_username || '';
  BOT_SCHEMA.reply_keyboard = Array.isArray(schemaData.reply_keyboard) ? schemaData.reply_keyboard : [];
  BOT_SCHEMA.commands = Array.isArray(schemaData.commands) ? schemaData.commands : [];
  BOT_SCHEMA.input_field_placeholder = schemaData.input_field_placeholder || '输入关键词搜索...';
  BOT_SCHEMA.body_vars = schemaData.body_vars || { config: [], dynamic: [] };
  BOT_SCHEMA.body_templates = schemaData.body_templates || {};

  const botUsername = (publicMenu && publicMenu.bot_username ? String(publicMenu.bot_username).replace(/^@/, '') : '')
    || String(BOT_SCHEMA.bot_username || '').replace(/^@/, '') || 'sousou_bot';
  // rootText 只保存后台配置的原始模板（含 {brand} 等占位），渲染后的欢迎语来自 previewRoot.text。
  let rootText = rootData && typeof rootData.text === 'string' ? rootData.text : '';
  let rootHintText = rootData && typeof rootData.hint === 'string' ? rootData.hint : '';
  let rootSaveTimer = null;
  let all = Array.isArray(menuData.menu_items) ? menuData.menu_items.map((n) => ({ ...n })) : [];
  let previewRoot = null;
  let previewPage = null;
  let previewFor = '__none__';
  let previewSeq = 0;
  let simPreview = null; // 实时预览栈顶：{ kind, label, input, capability, args, page }（真实后端渲染，只读、无副作用）
  let simBackStack = [];
  let keyboardOpen = true;
  try { keyboardOpen = localStorage.getItem('sousou.bot.keyboard_open') !== '0'; } catch (_) { /* ignore */ }
  let composerDraft = '';
  let profileOpen = false;
  let profileData = null;
  let profileForm = { name: '', short_description: '', description: '' };
  let profileTouched = false;
  let profileSaveTimer = null;
  let profileSeq = 0;
  const PREVIEW_UID = 88888888;
  const PREVIEW_NAME = '用户88888888';
  let menuButtonTemplate = null;
  let menuButtonSaveTimer = null;
  let cmdPopupIndex = 0;
  let cmdDismissed = false;
  let byId = new Map();
  const rebuildIndex = () => { byId = new Map(all.map((n) => [Number(n.id), n])); };
  rebuildIndex();

  const sortNodes = (arr) => arr.slice().sort((a, b) => (Number(a.slot) - Number(b.slot)) || (Number(a.sort) - Number(b.sort)) || (Number(a.id) - Number(b.id)));
  const parentIdOf = (node) => (node && node.parent_id != null && node.parent_id !== '' ? Number(node.parent_id) : null);
  const childrenOf = (parentId) => sortNodes(all.filter((n) => parentIdOf(n) === parentId));
  const ancestorsOf = (node) => {
    const out = [];
    let cur = node;
    let guard = 0;
    while (cur && guard < 64) {
      out.unshift(cur);
      cur = parentIdOf(cur) != null ? byId.get(parentIdOf(cur)) : null;
      guard += 1;
    }
    return out;
  };
  const isContainer = (node) => Boolean(node) && (node.kind === 'submenu' || node.kind === 'builtin' || childrenOf(Number(node.id)).length > 0);
  const nodeHasPage = (node) => Boolean(node) && ['submenu', 'builtin', 'hot_keywords', 'category_list', 'ranking_index', 'ranking_board', 'capability', 'page'].includes(node.kind);

  const resolveView = () => {
    const validPath = [];
    let expected = null;
    for (const raw of botMenuDesigner.path || []) {
      const id = Number(raw);
      const node = byId.get(id);
      if (!node || parentIdOf(node) !== expected) break;
      validPath.push(id);
      expected = id;
    }
    botMenuDesigner.path = validPath;
    const currentParentId = validPath.length ? validPath[validPath.length - 1] : null;
    const currentPage = currentParentId == null ? null : byId.get(currentParentId) || null;
    const pageButtons = childrenOf(currentParentId);
    let selectedId = botMenuDesigner.selected == null ? null : Number(botMenuDesigner.selected);
    const selectable = (id) => id === currentParentId || pageButtons.some((n) => Number(n.id) === id);
    if (selectedId == null || !byId.has(selectedId) || !selectable(selectedId)) {
      // 根层默认不选中任何按钮（右侧显示根欢迎语与页面级工具）；子层默认选中当前页面节点。
      selectedId = currentParentId != null ? currentParentId : null;
    }
    botMenuDesigner.selected = selectedId;
    const selected = selectedId == null ? null : byId.get(selectedId) || null;
    return { validPath, currentParentId, currentPage, pageButtons, selectedId, selected };
  };

  const phoneMount = h('div', { class: 'phone-mount' });
  const inspectorMount = h('aside', { class: 'bot-inspector' });

  let saveState = { text: '自动保存已开启', tone: '' };
  let saveStatusEl = null;
  let saveSeq = 0;
  const timers = new Map();
  const setSaveStatus = (text, tone = '') => {
    saveState = { text, tone };
    if (saveStatusEl && saveStatusEl.isConnected) {
      saveStatusEl.textContent = text;
      saveStatusEl.className = `menu-autosave ${tone}`.trim();
    }
  };
  const replaceLocal = (item) => {
    if (!item) return;
    const existing = all.find((n) => Number(n.id) === Number(item.id));
    if (existing) Object.assign(existing, item);
    else all.push({ ...item });
    rebuildIndex();
  };
  const persistNode = async (id) => {
    const node = byId.get(Number(id));
    if (!node) return;
    const seq = ++saveSeq;
    setSaveStatus('保存中…', 'saving');
    try {
      const res = await api('/api/admin/menu-items', { method: 'POST', body: botMenuApiBody(node) });
      if (res && res.menu_item) replaceLocal(res.menu_item);
      if (seq === saveSeq) setSaveStatus('已自动保存', 'saved');
      paintCrumbs();
      loadPreview();
    } catch (err) {
      if (seq === saveSeq) setSaveStatus('保存失败', 'error');
      toast(`自动保存失败：${errorMessage(err)}`, 'error');
    }
  };
  const scheduleSave = (id, delay = 450) => {
    const key = Number(id);
    if (timers.has(key)) clearTimeout(timers.get(key));
    setSaveStatus('待保存…', 'pending');
    timers.set(key, setTimeout(() => {
      timers.delete(key);
      persistNode(key);
    }, delay));
  };
  const flushSave = (id) => {
    const key = Number(id);
    if (timers.has(key)) { clearTimeout(timers.get(key)); timers.delete(key); }
    persistNode(key);
  };
  const dropSaveTimer = (id) => {
    const key = Number(id);
    if (timers.has(key)) { clearTimeout(timers.get(key)); timers.delete(key); }
  };

  const createNode = async (body) => {
    const payload = botMenuApiBody({
      id: 0,
      parent_id: null,
      slot: 0,
      sort: 10,
      label: '新按钮',
      icon: '🔹',
      body_text: '',
      kind: 'submenu',
      payload: {},
      visibility: 'all',
      enabled: true,
    }, body);
    const res = await api('/api/admin/menu-items', { method: 'POST', body: payload });
    if (!res || !res.menu_item) throw new Error('创建菜单节点失败');
    all.push({ ...res.menu_item });
    rebuildIndex();
    return res.menu_item;
  };
  const updateNode = async (node, patch) => {
    const res = await api('/api/admin/menu-items', { method: 'POST', body: botMenuApiBody(node, patch) });
    if (res && res.menu_item) replaceLocal(res.menu_item);
    return res && res.menu_item ? res.menu_item : null;
  };

  const persistRowLayout = async (rowsData) => {
    for (let r = 0; r < rowsData.length; r += 1) {
      const row = rowsData[r];
      for (let c = 0; c < row.length; c += 1) {
        const node = row[c];
        const slot = r;
        const sort = (c + 1) * 10;
        if (Number(node.slot) !== slot || Number(node.sort) !== sort) {
          await updateNode(node, { slot, sort });
        }
      }
    }
  };

  const selectNode = (id) => {
    simPreview = null;
    simBackStack = [];
    botMenuDesigner.menuButton = false;
    botMenuDesigner.selected = Number(id);
    paintPhone();
    paintInspector();
  };
  const openNode = (node) => {
    if (!node) return;
    simPreview = null;
    simBackStack = [];
    if (botMenuModeOf(node) === 'new_message') botMenuDesigner.refText = botMenuLabel(node) || '/start';
    botMenuDesigner.menuButton = false;
    botMenuDesigner.path = ancestorsOf(node).map((n) => Number(n.id));
    botMenuDesigner.selected = Number(node.id);
    paintAll();
  };
  const goUp = () => {
    simPreview = null;
    simBackStack = [];
    const view = resolveView();
    if (!view.validPath.length) return;
    const nextPath = view.validPath.slice(0, -1);
    botMenuDesigner.menuButton = false;
    botMenuDesigner.path = nextPath;
    botMenuDesigner.selected = nextPath.length ? nextPath[nextPath.length - 1] : null;
    paintAll();
  };

  const addChildToNode = async (parentId) => {
    let parent = byId.get(Number(parentId));
    if (!parent) return;
    try {
      if (parent.kind !== 'submenu' && parent.kind !== 'builtin') {
        await updateNode(parent, { kind: 'submenu', payload: {} });
        parent = byId.get(Number(parentId));
        toast('已将该按钮切换为自定义子菜单');
      }
      const kids = childrenOf(Number(parentId));
      const slot = kids.length ? Math.max(...kids.map((n) => Number(n.slot))) + 1 : 0;
      const created = await createNode({
        parent_id: Number(parentId),
        slot,
        sort: 10,
        label: '新按钮',
        icon: '🔹',
        kind: 'submenu',
        body_text: '',
      });
      botMenuDesigner.path = ancestorsOf(byId.get(Number(parentId))).map((n) => Number(n.id));
      botMenuDesigner.selected = Number(created.id);
      toast('已创建内部按钮，在右侧编辑文案');
      paintAll();
    } catch (err) {
      toast(`创建失败：${errorMessage(err)}`, 'error');
    }
  };

  const addSibling = async (mode = 'below') => {
    const view = resolveView();
    const sel = view.selected;
    try {
      if (!sel) {
        const siblings = childrenOf(view.currentParentId);
        const slot = siblings.length ? Math.max(...siblings.map((n) => Number(n.slot))) + 1 : 0;
        const created = await createNode({ parent_id: view.currentParentId, slot, sort: 10 });
        botMenuDesigner.selected = Number(created.id);
        toast('已创建按钮，在右侧编辑');
        paintAll();
        return;
      }
      const parentId = parentIdOf(sel);
      const siblings = childrenOf(parentId);
      if (mode === 'right') {
        const rowItems = siblings
          .filter((n) => Number(n.slot) === Number(sel.slot))
          .sort((a, b) => (Number(a.sort) - Number(b.sort)) || (Number(a.id) - Number(b.id)));
        if (rowItems.length >= 5) {
          toast('该行已有 5 个按钮，已在下方新建整行');
          const slot = Math.max(...siblings.map((n) => Number(n.slot))) + 1;
          const created = await createNode({ parent_id: parentId, slot, sort: 10 });
          botMenuDesigner.selected = Number(created.id);
          paintAll();
          return;
        }
        const created = await createNode({ parent_id: parentId, slot: Number(sel.slot), sort: 9999 });
        const row = childrenOf(parentId)
          .filter((n) => Number(n.slot) === Number(sel.slot))
          .sort((a, b) => (Number(a.sort) - Number(b.sort)) || (Number(a.id) - Number(b.id)));
        const ids = row.map((n) => Number(n.id)).filter((id) => id !== Number(created.id));
        const selIdx = ids.indexOf(Number(sel.id));
        ids.splice(selIdx + 1, 0, Number(created.id));
        for (let i = 0; i < ids.length; i += 1) {
          const node = byId.get(ids[i]);
          if (!node) continue;
          const sort = (i + 1) * 10;
          if (Number(node.sort) !== sort) await updateNode(node, { slot: Number(sel.slot), sort });
        }
        botMenuDesigner.selected = Number(created.id);
        toast('已在同一行添加按钮，宽度自动适应');
        paintAll();
        return;
      }
      const selRow = Number(sel.slot);
      const newSlot = selRow + 1;
      const toShift = siblings
        .filter((n) => Number(n.slot) >= newSlot)
        .sort((a, b) => Number(b.slot) - Number(a.slot));
      for (const node of toShift) await updateNode(node, { slot: Number(node.slot) + 1 });
      const created = await createNode({ parent_id: parentId, slot: newSlot, sort: 10 });
      botMenuDesigner.selected = Number(created.id);
      toast('已在下方创建整行按钮，在右侧编辑');
      paintAll();
    } catch (err) {
      toast(`创建失败：${errorMessage(err)}`, 'error');
    }
  };

  const moveSelected = async (dir) => {
    const view = resolveView();
    const sel = view.selected;
    if (!sel) return;
    const siblings = childrenOf(parentIdOf(sel));
    const ids = siblings.map((n) => Number(n.id));
    const idx = ids.indexOf(Number(sel.id));
    const swap = idx + dir;
    if (idx < 0 || swap < 0 || swap >= ids.length) return;
    const other = siblings[swap];
    try {
      await updateNode(sel, { slot: Number(other.slot), sort: Number(other.sort) });
      await updateNode(other, { slot: Number(sel.slot), sort: Number(sel.sort) });
      toast('位置已调整');
      paintAll();
    } catch (err) {
      toast(`调整失败：${errorMessage(err)}`, 'error');
    }
  };

  const deleteSelectedNow = async (alreadyDeleted = false) => {
    const view = resolveView();
    const sel = view.selected;
    if (!sel) return;
    if (!alreadyDeleted) {
      try {
        await api(`/api/admin/menu-items/${sel.id}`, { method: 'DELETE' });
      } catch (err) {
        toast(`删除失败：${errorMessage(err)}`, 'error');
        return;
      }
    }
    dropSaveTimer(sel.id);
    const removedIds = new Set([Number(sel.id)]);
    let grew = true;
    while (grew) {
      grew = false;
      for (const n of all) {
        if (!removedIds.has(Number(n.id)) && n.parent_id != null && removedIds.has(Number(n.parent_id))) {
          removedIds.add(Number(n.id));
          grew = true;
        }
      }
    }
    all = all.filter((n) => !removedIds.has(Number(n.id)));
    rebuildIndex();
    botMenuDesigner.path = (botMenuDesigner.path || []).filter((id) => !removedIds.has(Number(id)));
    botMenuDesigner.selected = null;
    toast(`已删除「${sel.label}」`);
    paintAll();
  };

  const paintCrumbs = () => {};

  const previewParams = (extra = {}) => {
    const params = new URLSearchParams();
    params.set('uid', String(PREVIEW_UID));
    params.set('name', PREVIEW_NAME);
    for (const [k, v] of Object.entries(extra || {})) {
      if (v == null || v === '') continue;
      params.set(k, String(v));
    }
    const qs = params.toString();
    return qs ? `?${qs}` : '';
  };

  const loadPreview = async () => {
    const view = resolveView();
    const key = view.currentPage ? Number(view.currentPage.id) : 'root';
    const seq = ++previewSeq;
    try {
      const data = await api(key === 'root'
        ? `/api/admin/menu-preview${previewParams()}`
        : `/api/admin/menu-preview${previewParams({ node_id: key })}`);
      if (seq !== previewSeq) return;
      if (key === 'root') previewRoot = data;
      else previewPage = data;
      previewFor = key;
    } catch (err) {
      if (seq !== previewSeq) return;
      previewFor = key;
      if (key === 'root') previewRoot = null;
      else previewPage = null;
    }
    if (!simPreview) paintPhone();
  };

  const loadBotProfile = async () => {
    const seq = ++profileSeq;
    try {
      const data = await api('/api/admin/bot-profile');
      if (seq !== profileSeq) return;
      profileData = data;
      if (!profileTouched) profileForm = { ...(data.profile || {}) };
      paintPhone();
      paintInspector();
    } catch (err) {
      toast(`加载 Bot 资料失败：${errorMessage(err)}`, 'error');
    }
  };
  const closeBotProfile = () => {
    profileOpen = false;
    paintPhone();
    paintInspector();
  };
  const openBotProfile = () => {
    if (simPreview) { goRoot(); return; }
    profileOpen = true;
    profileTouched = false;
    if (!profileData) profileForm = { name: '', short_description: '', description: '' };
    paintPhone();
    paintInspector();
    if (!profileData) loadBotProfile();
  };
  const profileFieldValue = (key) => {
    const raw = String((profileForm && profileForm[key]) || '').trim();
    const fallback = String((profileData && profileData.defaults && profileData.defaults[key]) || '');
    return botMenuExpandBrand(raw || fallback, BOT_SCHEMA.brand || currentBrandState());
  };
  // 与其他编排面板一致：输入防抖自动保存并推送（不再单独造一套“保存”按钮交互）。
  const scheduleBotProfileSave = () => {
    profileTouched = true;
    setSaveStatus('待保存…', 'pending');
    if (profileSaveTimer) clearTimeout(profileSaveTimer);
    profileSaveTimer = setTimeout(async () => {
      profileSaveTimer = null;
      setSaveStatus('保存中…', 'saving');
      try {
        const res = await api('/api/admin/bot-profile', {
          method: 'POST',
          body: {
            name: profileForm.name,
            short_description: profileForm.short_description,
            description: profileForm.description,
          },
        });
        if (profileData) {
          profileData.profile = res.profile;
          profileData.resolved = res.resolved;
        }
        profileTouched = false;
        const errs = Array.isArray(res.errors) ? res.errors : [];
        if (errs.length && !res.synced) {
          setSaveStatus('已保存，推送失败', 'error');
        } else {
          setSaveStatus(res.synced > 0 ? '已保存并同步' : '已自动保存', 'saved');
        }
      } catch (err) {
        setSaveStatus('保存失败', 'error');
        toast(`保存失败：${errorMessage(err)}`, 'error');
      }
    }, 700);
  };
  const paintProfilePhone = (screen, brandLetter) => {
    const username = (profileData && profileData.username) || botUsername;
    const displayName = profileFieldValue('name') || `@${username}`;
    const shortDesc = profileFieldValue('short_description');
    const desc = profileFieldValue('description');
    screen.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      showContextMenu(e.clientX, e.clientY, [
        { label: '↩ 返回聊天', run: closeBotProfile },
        { label: '✏️ 编辑 Bot 名称', run: () => { const inp = inspectorMount.querySelector('[aria-label="Bot 名称"]'); if (inp) { inp.focus(); inp.select(); } } },
      ]);
    });
    screen.append(
      h('div', { class: 'phone-chat-head phone-profile-head' },
        h('button', {
          type: 'button', class: 'phone-back', text: '‹', title: '返回聊天', 'aria-label': '返回聊天',
          onclick: closeBotProfile,
        }),
        h('b', { class: 'phone-profile-head-title', text: 'Bot 资料页' }),
        h('span', { class: 'phone-head-ico', text: '✏️', title: '在右侧编辑资料' })),
      h('div', { class: 'phone-profile-scroll' },
        h('div', { class: 'phone-profile-top' },
          h('div', { class: 'phone-profile-avatar', text: brandLetter }),
          h('div', { class: 'phone-profile-name', text: displayName }),
          h('div', { class: 'phone-profile-username', text: `@${username}` }),
          h('div', { class: 'phone-profile-meta', text: 'Bot · 资料页实时预览' }),
          h('div', { class: 'phone-profile-actions' },
            h('button', { type: 'button', class: 'phone-profile-act', text: '💬 消息', onclick: () => toast('「消息」是 Telegram 客户端按钮，不属于 Bot 配置') }),
            h('button', { type: 'button', class: 'phone-profile-act', text: '🔕 静音', onclick: () => toast('「静音」是 Telegram 客户端按钮，不属于 Bot 配置') }),
            h('button', { type: 'button', class: 'phone-profile-act', text: '⋯ 更多', onclick: () => toast('「更多」是 Telegram 客户端按钮，不属于 Bot 配置') }))),
        h('div', { class: 'phone-profile-section' },
          h('div', { class: 'phone-profile-label', text: '简介' }),
          h('div', { class: 'phone-profile-bio', text: shortDesc || '（未设置简介）' })),
        h('div', { class: 'phone-profile-handle' },
          h('span', { text: `@${username}` }),
          h('span', { class: 'phone-profile-qr', text: '▦', title: '二维码（Telegram 客户端）' })),
        h('button', {
          type: 'button', class: 'phone-profile-openapp', text: '打开应用',
          onclick: () => toast('「打开应用」由 @BotFather 的主 Mini App 配置决定，Bot API 不可修改'),
        }),
        h('div', { class: 'phone-profile-section' },
          h('div', { class: 'phone-profile-label', text: '描述' }),
          h('div', { class: 'phone-profile-desc', text: desc || '（未设置描述）' }))));
  };

  const pushSimPreview = (entry) => {
    if (simPreview) simBackStack.push(simPreview);
    simPreview = entry;
    paintPhone();
  };

  const openCapabilityPreview = async (capability, args = '', label = '') => {
    if (!capability) return;
    try {
      let page;
      if (capability === 'nav.start') {
        page = await api(`/api/admin/menu-preview${previewParams()}`);
      } else {
        page = await api(`/api/admin/menu-preview${previewParams({ capability, args })}`);
      }
      const cap = botMenuCapability(capability);
      pushSimPreview({
        kind: 'capability',
        capability,
        args: args || '',
        label: label || (cap ? cap.title : capability),
        page,
      });
    } catch (err) {
      toast(`该能力暂无独立页面预览（${errorMessage(err)}）`, 'error');
    }
  };

  /** 编排预览：按真实 s: 回调状态重渲染搜索结果页（与线上 Bot 同源）。 */
  const openSearchCallbackPreview = async (callback) => {
    const keyword = simPreview && simPreview.kind === 'message' ? simPreview.input : '';
    if (!keyword) return;
    try {
      const res = await api('/api/admin/bot-simulate', {
        method: 'POST',
        body: { text: keyword, callback, uid: PREVIEW_UID, name: PREVIEW_NAME },
      });
      if (!res || !res.page) throw new Error('empty response');
      simPreview = { kind: 'message', input: keyword, label: simPreview ? simPreview.label : keyword, page: res.page };
      paintPhone();
    } catch (err) {
      toast(`搜索分页预览失败：${errorMessage(err)}`, 'error');
    }
  };

  const sendSimulatorInput = async (text) => {
    const raw = String(text == null ? '' : text).trim();
    if (!raw) return;
    composerDraft = '';
    try {
      const res = await api('/api/admin/bot-simulate', {
        method: 'POST',
        body: { text: raw, uid: PREVIEW_UID, name: PREVIEW_NAME },
      });
      if (!res || !res.page) throw new Error('empty response');
      simBackStack = [];
      simPreview = { kind: 'message', input: raw, label: raw, page: res.page };
      paintPhone();
    } catch (err) {
      toast(`发送失败：${errorMessage(err)}`, 'error');
    }
  };

  const closeSimPreview = () => {
    if (!simPreview) return;
    simPreview = simBackStack.pop() || null;
    paintPhone();
  };

  const exitSimulation = () => {
    simPreview = null;
    simBackStack = [];
    paintPhone();
  };

  /** 编排态按钮：单击 = 执行点击 + 右侧显示该按钮内容（不再需要双击展开）。 */
  const executeDesignerNodeClick = (node) => {
    if (!node) return;
    simPreview = null;
    simBackStack = [];
    if (node.kind === 'capability') {
      selectNode(Number(node.id));
      const cap = node.payload && node.payload.capability;
      const args = (node.payload && node.payload.args) || '';
      if (cap) openCapabilityPreview(cap, args, botMenuLabel(node));
      return;
    }
    if (isContainer(node) || nodeHasPage(node)) {
      openNode(node);
      return;
    }
    selectNode(Number(node.id));
    if (node.kind === 'url' || node.kind === 'webapp') {
      const u = safeUrl((node.payload && node.payload.url) || '');
      if (u) window.open(u, '_blank', 'noopener,noreferrer');
      return;
    }
    toast(`按钮：${botMenuLabel(node)}`);
  };

  const goRoot = () => {
    simPreview = null;
    simBackStack = [];
    botMenuDesigner.menuButton = false;
    botMenuDesigner.path = [];
    botMenuDesigner.selected = null;
    botMenuDesigner.refText = '/start';
    paintAll();
  };

  const scheduleRootSave = (text = rootText, hint = rootHintText) => {
    if (typeof text === 'string') rootText = text;
    if (typeof hint === 'string') rootHintText = hint;
    setSaveStatus('待保存…', 'pending');
    if (rootSaveTimer) clearTimeout(rootSaveTimer);
    rootSaveTimer = setTimeout(async () => {
      rootSaveTimer = null;
      setSaveStatus('保存中…', 'saving');
      try {
        const res = await api('/api/admin/menu-root', { method: 'POST', body: { text: rootText, hint: rootHintText } });
        if (res && typeof res.text === 'string') rootText = res.text;
        if (res && typeof res.hint === 'string') rootHintText = res.hint;
        setSaveStatus('已自动保存', 'saved');
        await loadPreview();
      } catch (err) {
        setSaveStatus('保存失败', 'error');
        toast(`保存失败：${errorMessage(err)}`, 'error');
      }
    }, 600);
  };

  const confirmDeleteSelected = async () => {
    const view = resolveView();
    const sel = view.selected;
    if (!sel) return;
    const kids = childrenOf(Number(sel.id));
    const done = await formDialog({
      title: `删除按钮「${botMenuLabel(sel)}」？`,
      description: kids.length ? `将同时删除其下 ${kids.length} 个直接子按钮及全部后代，Bot 菜单即时生效。` : '删除后 Bot 菜单即时生效。',
      submitLabel: '删除',
      tone: 'danger',
      onSubmit: () => api(`/api/admin/menu-items/${sel.id}`, { method: 'DELETE' }),
    });
    if (done !== null) await deleteSelectedNow(true);
  };

  const parseActionCallback = (cb) => {
    if (typeof cb !== 'string' || !cb.startsWith('a:')) return null;
    const rest = cb.slice(2);
    const idx = rest.indexOf(':');
    return idx < 0 ? { cap: rest, args: '' } : { cap: rest.slice(0, idx), args: rest.slice(idx + 1) };
  };

  const duplicateNode = async () => {
    const view = resolveView();
    const sel = view.selected;
    if (!sel) return;
    try {
      const parentId = parentIdOf(sel);
      const siblings = childrenOf(parentId);
      const row = siblings.filter((n) => Number(n.slot) === Number(sel.slot));
      let slot = Number(sel.slot);
      let sort = Number(sel.sort || 10) + 5;
      if (row.length >= 5) {
        slot = siblings.length ? Math.max(...siblings.map((n) => Number(n.slot))) + 1 : 0;
        sort = 10;
      }
      const created = await createNode({
        parent_id: parentId,
        slot,
        sort,
        label: `${sel.label || '按钮'} 副本`,
        icon: sel.icon || '',
        body_text: sel.body_text || '',
        kind: sel.kind || 'submenu',
        payload: sel.payload && typeof sel.payload === 'object' ? JSON.parse(JSON.stringify(sel.payload)) : {},
        visibility: sel.visibility || 'all',
        enabled: sel.enabled !== false,
      });
      botMenuDesigner.selected = Number(created.id);
      toast('已复制按钮');
      paintAll();
    } catch (err) {
      toast(`复制失败：${errorMessage(err)}`, 'error');
    }
  };

  // 输入框左下角 BotMenuButton 文案：与品牌配置共用同一模板（默认 {英文}发现）。
  const currentMenuButtonTemplate = () => {
    if (menuButtonTemplate != null) return menuButtonTemplate;
    return (BOT_SCHEMA.brand && BOT_SCHEMA.brand.menu_button) || currentBrandState().menu_button || '{英文}发现';
  };
  const botMenuButtonLabel = () => {
    if (menuButtonTemplate != null) {
      return botMenuExpandBrand(menuButtonTemplate, BOT_SCHEMA.brand || currentBrandState()) || '菜单';
    }
    if (previewRoot && previewRoot.menu_button) return previewRoot.menu_button;
    if (BOT_SCHEMA.menu_button_text) return BOT_SCHEMA.menu_button_text;
    return botMenuExpandBrand(currentMenuButtonTemplate(), BOT_SCHEMA.brand || currentBrandState()) || '菜单';
  };
  const selectMenuButton = () => {
    simPreview = null;
    simBackStack = [];
    profileOpen = false;
    botMenuDesigner.menuButton = true;
    botMenuDesigner.selected = null;
    paintPhone();
    paintInspector();
  };
  const openBotMenuButton = () => {
    window.open('/feed', '_blank', 'noopener,noreferrer');
  };
  const scheduleMenuButtonSave = (template) => {
    menuButtonTemplate = template;
    setSaveStatus('待保存…', 'pending');
    if (menuButtonSaveTimer) clearTimeout(menuButtonSaveTimer);
    menuButtonSaveTimer = setTimeout(async () => {
      menuButtonSaveTimer = null;
      setSaveStatus('保存中…', 'saving');
      try {
        const merged = { ...currentBrandState(), ...(BOT_SCHEMA.brand || {}) };
        const res = await api('/api/admin/brand', {
          method: 'POST',
          body: {
            name: merged.name || '',
            latin: merged.latin || '',
            official_channel: merged.official_channel || '',
            backup_bot: merged.backup_bot || '',
            menu_button: menuButtonTemplate != null ? menuButtonTemplate : (merged.menu_button || '{英文}发现'),
          },
        });
        const serverBrand = (res && res.brand) || {};
        const tmpl = serverBrand.menu_button || menuButtonTemplate || '{英文}发现';
        menuButtonTemplate = null;
        setBrandState(serverBrand);
        BOT_SCHEMA.brand = { ...(BOT_SCHEMA.brand || {}), ...serverBrand };
        BOT_SCHEMA.menu_button_text = botMenuExpandBrand(tmpl, BOT_SCHEMA.brand);
        if (previewRoot) previewRoot = { ...previewRoot, menu_button: BOT_SCHEMA.menu_button_text };
        applyBrandChrome(serverBrand);
        const chip = phoneMount.querySelector('.phone-bot-chip');
        if (chip) chip.textContent = botMenuButtonLabel();
        setSaveStatus('已自动保存', 'saved');
        loadPreview();
      } catch (err) {
        setSaveStatus('保存失败', 'error');
        toast(`保存失败：${errorMessage(err)}`, 'error');
      }
    }, 450);
  };
  const privateCommands = () => (BOT_SCHEMA.commands || []).filter((c) => !c.scope || c.scope === 'private');
  const matchComposerCommands = (value) => {
    if (cmdDismissed) return [];
    const v = String(value || '');
    if (!v.startsWith('/') || /\s/.test(v)) return [];
    const q = v.slice(1).toLowerCase();
    return privateCommands().filter((c) => String(c.name || '').toLowerCase().startsWith(q));
  };

  const paintPhone = () => {
    const view = resolveView();
    const { validPath, currentPage, pageButtons, selectedId } = view;
    const screen = h('div', { class: 'phone-screen' });
    const brandLetter = Array.from(String((BOT_SCHEMA.brand && BOT_SCHEMA.brand.name) || currentBrandState().name || 'S'))[0] || 'S';
    // 鼠标滚轮直接滚动手机内聊天/资料内容（不带动整页）。
    screen.addEventListener('wheel', (e) => {
      const scroller = screen.querySelector('.phone-chat, .phone-profile-scroll');
      if (!scroller) return;
      const max = scroller.scrollHeight - scroller.clientHeight;
      if (max <= 0) return;
      scroller.scrollTop = Math.max(0, Math.min(max, scroller.scrollTop + e.deltaY));
      e.preventDefault();
    }, { passive: false });

    if (profileOpen) {
      paintProfilePhone(screen, brandLetter);
      phoneMount.replaceChildren(h('div', { class: 'phone-shell' }, screen));
      return;
    }

    screen.append(h('div', { class: 'phone-chat-head' },
      h('button', {
        type: 'button', class: 'phone-back',
        title: '返回上一级',
        'aria-label': '返回上一级',
        text: '‹',
        disabled: validPath.length === 0 && !simPreview,
        onclick: () => { if (simPreview) closeSimPreview(); else goUp(); },
      }),
      h('div', { class: 'phone-avatar', text: brandLetter, title: '点击查看 Bot 资料页', onclick: () => openBotProfile() }),
      h('div', {
        class: 'phone-chat-title',
        title: simPreview ? '退出实时预览' : '点击查看 Bot 资料页',
        onclick: () => { if (simPreview) exitSimulation(); else openBotProfile(); },
      },
        h('b', { text: `@${botUsername}` }),
        h('span', { text: simPreview ? (simPreview.kind === 'message' ? '消息测试 · 实时返回' : `实时页面 · ${simPreview.label || simPreview.capability || '预览'}`) : 'Bot 主菜单 · 实时预览' })),
      h('span', { class: 'phone-head-ico', text: '🔍' }),
      simPreview
        ? h('button', { type: 'button', class: 'phone-head-exit', text: '↩ 编排', title: '退出实时预览，返回编排', onclick: exitSimulation })
        : h('span', { class: 'phone-head-ico', text: '⋮' })));

    const chat = h('div', { class: 'phone-chat' });
    const isLive = !!simPreview;
    const isMessageLive = isLive && simPreview.kind === 'message';
    // 与 TG 一致：点击内联按钮只是原地 editMessageText，用户发出的消息、引用标题（超级管理员 / 指令）都应保留。
    const outgoingText = isMessageLive && simPreview.input ? simPreview.input : '/start';
    chat.append(h('div', { class: 'phone-out-row' },
      h('div', { class: 'phone-out-bubble' },
        h('span', { text: outgoingText }),
        h('small', { text: '✓✓' }))));

    const card = h('div', { class: `phone-bot-card${isLive ? ' is-live' : ''}` });
    card.append(h('div', { class: 'phone-quote' },
      h('div', { class: 'phone-quote-name', text: '超级管理员' }),
      h('div', { class: 'phone-quote-text', text: isMessageLive && simPreview.input ? simPreview.input : (botMenuDesigner.refText || '/start') })));

    const realPage = simPreview
      ? simPreview.page
      : currentPage
        ? (previewFor === Number(currentPage.id) ? previewPage : null)
        : (previewFor === 'root' ? previewRoot : null);

    // 正文按 Telegram HTML 白名单真实渲染（加粗/斜体/等宽/链接），后台预览与 TG 实际看到的一致。
    let bodyHtml = '';
    if (!currentPage && !simPreview && rootText.trim()) {
      bodyHtml = botMenuExpandBrand(rootText);
    } else if (realPage && typeof realPage.text === 'string' && realPage.text !== '') {
      bodyHtml = realPage.text;
    } else if (simPreview) {
      bodyHtml = '';
    } else if (!currentPage) {
      const latin = (BOT_SCHEMA.brand && BOT_SCHEMA.brand.latin) || currentBrandState().latin || 'SouSou';
      const fallback = `🔍 发送关键词来寻找群组、频道或视频。\n🚀 每月 500万+ 用户用 ${latin} 搜遍全网\n群组 · 频道 · 视频`;
      bodyHtml = botMenuExpandBrand(rootText || '') || fallback;
    } else {
      bodyHtml = botMenuExpandBrand(currentPage.body_text || '') || '加载真实预览中…';
    }
    const textEl = h('div', { class: 'phone-text' });
    renderTelegramHtml(textEl, bodyHtml || '（该页面暂无正文）');
    const textArea = h('div', {
      class: `phone-text-area${simPreview ? ' is-sim' : ''}`,
      title: simPreview ? '实时预览（只读）' : '页面正文在右侧面板编辑',
    }, textEl);
    card.append(textArea);

    // ---- 键盘：直接渲染后端 PageView 行（与 Telegram 完全同源），再用 node_id 映射回可编排节点 ----
    const rows = [];
    const realRows = realPage && Array.isArray(realPage.rows) ? realPage.rows : null;
    const editableIds = new Set(pageButtons.map((n) => Number(n.id)));
    if (simPreview && realRows) {
      for (const r of realRows) {
        const items = (r || []).map((b) => {
          const m = typeof b.callback === 'string' ? b.callback.match(/^m:[^:]+:(\d+)$/) : null;
          return { realBtn: b, navId: b.node_id != null ? Number(b.node_id) : (m ? Number(m[1]) : null) };
        });
        if (items.length) rows.push({ items });
      }
    } else if (realRows) {
      for (const r of realRows) {
        const items = [];
        for (const b of (r || [])) {
          const nid = b.node_id != null ? Number(b.node_id) : null;
          const m = typeof b.callback === 'string' ? b.callback.match(/^m:[^:]+:(\d+)$/) : null;
          if (nid != null && editableIds.has(nid) && byId.has(nid)) {
            const node = byId.get(nid);
            items.push({ node, displayText: b.text || botMenuLabel(node), realBtn: b });
          } else {
            items.push({ realBtn: b, navId: nid != null ? nid : (m ? Number(m[1]) : null) });
          }
        }
        if (items.length) rows.push({ items });
      }
      // 停用的直接子节点：TG 不下发，但编排器需要可见可编辑（追加为“停用”行）
      const seen = new Set();
      for (const r of rows) for (const it of r.items) if (it.node) seen.add(Number(it.node.id));
      const hiddenNodes = pageButtons.filter((n) => !seen.has(Number(n.id)));
      const bySlot = new Map();
      for (const n of hiddenNodes) {
        const sl = Number(n.slot) || 0;
        if (!bySlot.has(sl)) bySlot.set(sl, []);
        bySlot.get(sl).push(n);
      }
      for (const list of [...bySlot.entries()].sort((x, y) => x[0] - y[0]).map((e) => e[1])) {
        rows.push({ items: list.map((node) => ({ node, displayText: botMenuLabel(node), disabledExtra: true })) });
      }
    } else if (!simPreview) {
      // 预览尚未返回：先用菜单树子节点兜底渲染
      const bySlot = new Map();
      for (const n of pageButtons) {
        const sl = Number(n.slot) || 0;
        if (!bySlot.has(sl)) bySlot.set(sl, []);
        bySlot.get(sl).push(n);
      }
      for (const list of [...bySlot.entries()].sort((x, y) => x[0] - y[0]).map((e) => e[1])) {
        rows.push({ items: list.map((node) => ({ node, displayText: botMenuLabel(node) })) });
      }
    }

    const kb = h('div', { class: 'phone-kb' });
    const rowEls = [];
    let suppressClickUntil = 0;
    const nodeRowsData = () => {
      const out = [];
      for (const r of rows) {
        const nodes = r.items
          .filter((it) => it.node)
          .map((it) => byId.get(Number(it.node.id)) || it.node)
          .filter(Boolean);
        if (nodes.length) out.push(nodes);
      }
      return out;
    };
    const realButtonClick = (b, navId) => {
      const isLink = b.kind === 'url' || b.kind === 'webapp';
      if (isLink) {
        const u = safeUrl(b.url || '');
        if (u) window.open(u, '_blank', 'noopener,noreferrer');
        return;
      }
      const act = parseActionCallback(b.callback);
      if (navId != null) {
        if (navId === 0) { exitSimulation(); goRoot(); return; }
        const target = byId.get(Number(navId));
        if (target) {
          executeDesignerNodeClick(target);
          return;
        }
      }
      if (act) {
        if (act.cap === 'nav.start') { exitSimulation(); goRoot(); return; }
        openCapabilityPreview(act.cap, act.args, b.text);
        return;
      }
      if (typeof b.callback === 'string' && b.callback.startsWith('s:')) {
        openSearchCallbackPreview(b.callback);
        return;
      }
      toast(`真实交互按钮：${b.text}`);
    };

    for (const row of rows) {
      const rowEl = h('div', { class: 'phone-kb-row', dataset: { cols: String(row.items.length) } });
      rowEls.push(rowEl);
      for (const entry of row.items) {
        const node = entry.node || null;
        if (!node) {
          const b = entry.realBtn || {};
          const isLink = b.kind === 'url' || b.kind === 'webapp';
          const btn = h('button', {
            type: 'button',
            class: `phone-kb-btn is-real${isLink ? ' is-link' : ''}`,
            dataset: { real: '1' },
            title: b.callback ? `Telegram 真实交互 · ${b.callback}` : (b.url ? `Telegram 真实交互 · ${b.url}` : 'Telegram 真实交互'),
          });
          btn.append(h('span', { class: 'kb-label', text: b.text || '（空）' }));
          btn._botBtn = { b, navId: entry.navId };
          btn.addEventListener('click', (e) => { e.stopPropagation(); realButtonClick(b, entry.navId); });
          rowEl.append(btn);
          continue;
        }
        const id = Number(node.id);
        const container = isContainer(node);
        const labelText = entry.displayText || botMenuLabel(node) || '（未命名）';
        const btn = h('button', {
          type: 'button',
          dataset: { id: String(id) },
          class: `phone-kb-btn${selectedId === id ? ' is-selected' : ''}${node.enabled === false ? ' is-off' : ''}${container ? ' is-container' : ''}`,
          title: `${botMenuLabel(node)} · ${botMenuTargetSummary(node, childrenOf(id).length)}${node.enabled === false ? ' · 已停用（TG 不下发）' : ''}`,
        });
        btn.append(h('span', { class: 'kb-label', text: labelText }));
        if (node.enabled === false) btn.append(h('span', { class: 'kb-off-tag', text: '停用' }));
        if (container || nodeHasPage(node)) {
          btn.append(h('span', {
            class: 'kb-drill', title: container ? '进入下一层' : '打开此页面', text: '›',
          }));
        }
        btn.addEventListener('click', (e) => {
          e.stopPropagation();
          if (Date.now() < suppressClickUntil) return;
          executeDesignerNodeClick(node);
        });

        let pressTimer = null;
        let pressStart = null;
        let dragging = false;
        let ghost = null;
        let grabX = 0;
        let grabY = 0;
        let currentPlan = null;
        let dropLine = null;

        const clearHighlights = () => {
          rowEls.forEach((el) => el.classList.remove('is-drop-row'));
          rowEls.forEach((el) => el.querySelectorAll('.phone-kb-btn').forEach((b) => b.classList.remove('drop-before', 'drop-after')));
          if (dropLine) { dropLine.remove(); dropLine = null; }
        };
        const computePlan = (x, y) => {
          const el = document.elementFromPoint(x, y);
          const over = el && el.closest ? el.closest('.phone-kb-btn[data-id]') : null;
          const nodeBtnEls = Array.from(kb.querySelectorAll('.phone-kb-btn[data-id]')).filter((b) => Number(b.dataset.id) !== id);
          if (!nodeBtnEls.length) return null;
          if (over) {
            const overId = Number(over.dataset.id);
            if (overId !== id) {
              const targetRow = nodeRowsData().find((r) => r.some((n) => Number(n.id) === overId));
              const count = targetRow ? targetRow.filter((n) => Number(n.id) !== id).length : 0;
              if (count >= 5) return { type: 'new-row', anchorId: overId, side: 'after' };
              const rect = over.getBoundingClientRect();
              return { type: 'join', anchorId: overId, side: x > rect.left + rect.width / 2 ? 'after' : 'before', overBtn: over };
            }
          }
          let chosen = null;
          for (const b of nodeBtnEls) {
            const r = b.getBoundingClientRect();
            if (y < r.top + r.height * 0.5) { chosen = { anchorId: Number(b.dataset.id), side: 'before' }; break; }
          }
          if (!chosen) {
            const last = nodeBtnEls[nodeBtnEls.length - 1];
            chosen = { anchorId: Number(last.dataset.id), side: 'after' };
          }
          return { type: 'new-row', anchorId: chosen.anchorId, side: chosen.side };
        };
        const paintPlan = (plan) => {
          clearHighlights();
          if (!plan) return;
          if (plan.type === 'join') {
            const anchorEl = kb.querySelector(`.phone-kb-btn[data-id="${plan.anchorId}"]`);
            const anchorRow = anchorEl ? anchorEl.closest('.phone-kb-row') : null;
            if (anchorRow) anchorRow.classList.add('is-drop-row');
            if (plan.overBtn) plan.overBtn.classList.add(plan.side === 'before' ? 'drop-before' : 'drop-after');
          } else {
            dropLine = h('div', { class: 'phone-kb-drop-line' });
            const anchorEl = kb.querySelector(`.phone-kb-btn[data-id="${plan.anchorId}"]`);
            const anchorRow = anchorEl ? anchorEl.closest('.phone-kb-row') : null;
            if (anchorRow) kb.insertBefore(dropLine, plan.side === 'before' ? anchorRow : anchorRow.nextSibling);
            else kb.append(dropLine);
          }
        };
        const cleanupDrag = () => {
          clearHighlights();
          if (ghost) { ghost.remove(); ghost = null; }
          btn.classList.remove('is-dragging');
          document.removeEventListener('pointermove', onMove);
          document.removeEventListener('pointerup', onUp);
          document.removeEventListener('pointercancel', onCancel);
        };
        const applyDrop = async () => {
          const plan = currentPlan;
          if (!plan) return;
          const a = byId.get(id);
          if (!a) return;
          const cleanRows = nodeRowsData()
            .map((r) => r.filter((n) => Number(n.id) !== id))
            .filter((r) => r.length > 0);
          if (plan.type === 'join') {
            const targetRow = cleanRows.find((r) => r.some((n) => Number(n.id) === plan.anchorId));
            if (!targetRow) {
              cleanRows.push([a]);
            } else {
              const pos = targetRow.findIndex((n) => Number(n.id) === plan.anchorId);
              targetRow.splice(plan.side === 'after' ? pos + 1 : pos, 0, a);
            }
          } else {
            const rowIdx = cleanRows.findIndex((r) => r.some((n) => Number(n.id) === plan.anchorId));
            if (rowIdx < 0) {
              cleanRows.push([a]);
            } else {
              cleanRows.splice(plan.side === 'before' ? rowIdx : rowIdx + 1, 0, [a]);
            }
          }
          try {
            await persistRowLayout(cleanRows);
            toast('位置已保存');
            paintAll();
          } catch (err) {
            toast(`位置保存失败：${errorMessage(err)}`, 'error');
          }
        };
        const onMove = (e) => {
          if (!dragging) return;
          if (ghost) {
            ghost.style.left = `${e.clientX - grabX}px`;
            ghost.style.top = `${e.clientY - grabY}px`;
          }
          currentPlan = computePlan(e.clientX, e.clientY);
          paintPlan(currentPlan);
        };
        const onUp = () => {
          if (!dragging) return;
          dragging = false;
          const plan = currentPlan;
          cleanupDrag();
          suppressClickUntil = Date.now() + 320;
          if (plan) applyDrop();
        };
        const onCancel = () => {
          if (pressTimer) { clearTimeout(pressTimer); pressTimer = null; }
          if (dragging) {
            dragging = false;
            cleanupDrag();
          }
          pressStart = null;
        };
        const activateDrag = (e) => {
          if (simPreview) return;
          dragging = true;
          suppressClickUntil = Date.now() + 450;
          const rect = btn.getBoundingClientRect();
          grabX = e.clientX - rect.left;
          grabY = e.clientY - rect.top;
          ghost = h('div', {
            class: 'phone-drag-ghost',
            text: btn.textContent.replace('›', '').trim(),
            style: { width: `${rect.width}px`, left: `${rect.left}px`, top: `${rect.top}px` },
          });
          document.body.append(ghost);
          btn.classList.add('is-dragging');
          currentPlan = null;
          document.addEventListener('pointermove', onMove);
          document.addEventListener('pointerup', onUp);
          document.addEventListener('pointercancel', onCancel);
        };
        btn.addEventListener('pointerdown', (e) => {
          if (simPreview || e.button !== 0) return;
          pressStart = { x: e.clientX, y: e.clientY };
          if (pressTimer) clearTimeout(pressTimer);
          pressTimer = setTimeout(() => {
            if (!pressStart) return;
            activateDrag({ clientX: pressStart.x, clientY: pressStart.y });
          }, 280);
          if (btn.setPointerCapture) { try { btn.setPointerCapture(e.pointerId); } catch (_) { /* ignore */ } }
        });
        btn.addEventListener('pointermove', (e) => {
          if (!pressStart || dragging) return;
          if (Math.hypot(e.clientX - pressStart.x, e.clientY - pressStart.y) > 6) {
            if (pressTimer) { clearTimeout(pressTimer); pressTimer = null; }
            pressStart = null;
          }
        });
        btn.addEventListener('pointerup', () => {
          if (dragging) return;
          if (pressTimer) { clearTimeout(pressTimer); pressTimer = null; }
          pressStart = null;
        });
        btn.addEventListener('pointercancel', onCancel);
        rowEl.append(btn);
      }
      kb.append(rowEl);
    }
    if (rows.length) card.append(kb);
    chat.append(card);
    // /start 真实流程 = 第一条欢迎语（含内联菜单）+ 第二条输入框提示（携带 ReplyKeyboardMarkup）。
    if (!currentPage && !simPreview) {
      const hintTpl = rootHintText.trim() ? rootHintText : ((BOT_SCHEMA.body_templates && BOT_SCHEMA.body_templates.start_hint) || '');
      const hintText = rootHintText.trim()
        ? botMenuPlainText(botMenuExpandBrand(rootHintText)).trim()
        : ((previewRoot && previewRoot.hint_text) || botMenuPlainText(botMenuExpandBrand(hintTpl))).trim();
      if (hintText) {
        chat.append(h('div', { class: 'phone-bot-card phone-hint-card' },
          h('div', { class: 'phone-text-area' },
            h('div', { class: 'phone-text', text: hintText }))));
      }
    }
    screen.append(chat);

    const cmdPop = h('div', { class: 'phone-cmd-pop', role: 'listbox', 'aria-label': '命令列表', hidden: true });
    const renderCmdRows = (items) => {
      cmdPop.replaceChildren(...items.map((c, i) => h('button', {
        type: 'button', role: 'option', class: `phone-cmd-item${i === cmdPopupIndex ? ' is-active' : ''}`,
        onmousedown: (e) => e.preventDefault(),
        onclick: () => pickCommand(c.name),
      }, h('span', { class: 'phone-cmd-name', text: `/${c.name}` }), h('span', { class: 'phone-cmd-desc', text: botMenuExpandBrand(c.description || '') }))));
    };
    const refreshCmdPopup = () => {
      const items = matchComposerCommands(composerInput.value);
      if (cmdPopupIndex >= items.length) cmdPopupIndex = 0;
      cmdPop.hidden = !items.length;
      renderCmdRows(items);
    };
    const pickCommand = (name) => {
      composerDraft = '';
      cmdDismissed = false;
      cmdPopupIndex = 0;
      sendSimulatorInput(`/${name}`);
    };
    const collapseKeyboardWhileTyping = () => {
      if (!keyboardOpen) return false;
      const caret = composerInput.selectionStart == null ? composerInput.value.length : composerInput.selectionStart;
      keyboardOpen = false;
      try { localStorage.setItem('sousou.bot.keyboard_open', '0'); } catch (_) { /* ignore */ }
      composerDraft = composerInput.value;
      paintPhone();
      requestAnimationFrame(() => {
        const next = phoneMount.querySelector('.phone-input');
        if (next) {
          next.focus({ preventScroll: true });
          try { next.setSelectionRange(caret, caret); } catch (_) { /* ignore */ }
        }
      });
      return true;
    };
    const composerInput = h('input', {
      type: 'text',
      class: 'phone-input',
      value: composerDraft,
      placeholder: keyboardOpen ? (BOT_SCHEMA.input_field_placeholder || '🔍 输入关键词搜索...') : '输入消息...',
      'aria-label': '在预览手机中输入消息或命令',
      autocomplete: 'off',
    });
    composerInput.addEventListener('input', () => {
      composerDraft = composerInput.value;
      cmdDismissed = false;
      cmdPopupIndex = 0;
      // 输入任何内容即折叠展开的 ReplyKeyboard（保留焦点与光标）。
      if (composerInput.value !== '' && keyboardOpen && collapseKeyboardWhileTyping()) return;
      refreshCmdPopup();
    });
    composerInput.addEventListener('keydown', (e) => {
      const items = matchComposerCommands(composerInput.value);
      if (items.length) {
        if (e.key === 'ArrowDown') {
          e.preventDefault();
          cmdPopupIndex = (cmdPopupIndex + 1) % items.length;
          refreshCmdPopup();
          return;
        }
        if (e.key === 'ArrowUp') {
          e.preventDefault();
          cmdPopupIndex = (cmdPopupIndex - 1 + items.length) % items.length;
          refreshCmdPopup();
          return;
        }
        if (e.key === 'Tab') {
          e.preventDefault();
          const hit = items[Math.min(cmdPopupIndex, items.length - 1)];
          composerInput.value = `/${hit.name}`;
          composerDraft = composerInput.value;
          cmdPopupIndex = 0;
          refreshCmdPopup();
          return;
        }
        if (e.key === 'Escape') {
          e.preventDefault();
          cmdDismissed = true;
          refreshCmdPopup();
          return;
        }
        if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
          e.preventDefault();
          const hit = items[Math.min(cmdPopupIndex, items.length - 1)];
          pickCommand(hit.name);
          return;
        }
      }
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        const value = composerInput.value;
        composerDraft = '';
        cmdDismissed = false;
        sendSimulatorInput(value);
      }
    });
    if (composerDraft) refreshCmdPopup();
    const tgIco = (children) => s('svg', {
      viewBox: '0 0 24 24', width: 19, height: 19, fill: 'none', stroke: 'currentColor',
      'stroke-width': 1.7, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true',
    }, ...children);
    const menuBtn = h('button', {
      type: 'button',
      class: `phone-bot-chip${botMenuDesigner.menuButton ? ' is-selected' : ''}`,
      title: 'BotMenuButton（setChatMenuButton）：点击选中并在右侧编辑；右键可打开 MiniApp',
      'aria-label': `左下角按钮 ${botMenuButtonLabel()}`,
      text: botMenuButtonLabel(),
      onclick: (e) => { e.stopPropagation(); selectMenuButton(); },
    });
    const attachBtn = h('button', {
      type: 'button', class: 'phone-input-ico', title: '附件（Telegram 客户端原生按钮）', 'aria-label': '附件',
      onclick: () => toast('附件按钮由 Telegram 客户端提供，不属于 Bot 配置'),
    }, tgIco([s('path', { d: 'M21.4 11.05 12.2 20.25a5.5 5.5 0 0 1-7.78-7.78l9.2-9.2a3.67 3.67 0 1 1 5.18 5.19l-9.19 9.2a1.83 1.83 0 0 1-2.59-2.6l8.49-8.48' })]));
    const emojiBtn = h('button', {
      type: 'button', class: 'phone-input-ico', title: '表情（Telegram 客户端原生按钮）', 'aria-label': '表情',
      onclick: () => toast('表情面板由 Telegram 客户端提供'),
    }, tgIco([s('circle', { cx: 12, cy: 12, r: 9 }), s('path', { d: 'M8.4 14.2c.9 1.4 2.1 2.1 3.6 2.1s2.7-.7 3.6-2.1M9 9.6h.01M15 9.6h.01' })]));
    const kbToggle = h('button', {
      type: 'button',
      class: `phone-input-ico phone-kb-toggle${keyboardOpen ? ' is-open' : ''}`,
      title: keyboardOpen ? '收起键盘（ReplyKeyboardMarkup）' : '展开键盘（ReplyKeyboardMarkup）',
      'aria-label': keyboardOpen ? '收起键盘' : '展开键盘',
      onclick: () => {
        keyboardOpen = !keyboardOpen;
        try { localStorage.setItem('sousou.bot.keyboard_open', keyboardOpen ? '1' : '0'); } catch (_) { /* ignore */ }
        paintPhone();
      },
    }, keyboardOpen
      ? tgIco([s('rect', { x: 3, y: 5, width: 18, height: 14, rx: 3 }), s('path', { d: 'm8 10.5 4 4 4-4' })])
      : tgIco([s('rect', { x: 3, y: 5, width: 18, height: 14, rx: 3 }), s('path', { d: 'M8 10h.01M12 10h.01M16 10h.01M8 14h.01M12 14h.01M16 14h.01' })]));
    const micBtn = h('button', {
      type: 'button', class: 'phone-input-ico', title: '语音消息（Telegram 客户端原生按钮）', 'aria-label': '语音消息',
      onclick: () => toast('麦克风由 Telegram 客户端提供，不属于 Bot 配置'),
    }, tgIco([s('rect', { x: 9, y: 3, width: 6, height: 11, rx: 3 }), s('path', { d: 'M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21' })]));
    const replyItems = BOT_SCHEMA.reply_keyboard || [];
    const replyRow = keyboardOpen && replyItems.length
      ? h('div', { class: 'phone-reply-kb' }, replyItems.map((item) => h('button', {
          type: 'button', class: 'phone-reply-btn', text: item.label, title: `ReplyKeyboardMarkup → ${item.capability}`,
          onclick: () => sendSimulatorInput(item.label),
        })))
      : null;
    // 与 Telegram 客户端一致：合并态（收起键盘）右侧 3 个按钮（展开键盘 / 表情 / 麦克风）；
    // 展开态隐藏表情按钮，仅保留收起键盘 / 麦克风。
    screen.append(h('div', { class: 'phone-composer-wrap' },
      cmdPop,
      h('div', { class: 'phone-compose' }, menuBtn, attachBtn, composerInput, kbToggle, keyboardOpen ? null : emojiBtn, micBtn),
      replyRow));

    screen.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      if (e.target.closest('input, textarea')) return;
      const fresh = resolveView();
      const x = e.clientX;
      const y = e.clientY;
      if (simPreview) {
        const items = [{ label: `ℹ️ 实时预览：${simPreview.label || simPreview.capability || '页面'}（只读）`, run: () => {} }];
        if (simBackStack.length) items.push({ label: '‹ 上一层', run: closeSimPreview });
        items.push({ label: '↩ 返回编排', run: exitSimulation });
        showContextMenu(x, y, items);
        return;
      }
      const chipEl = e.target.closest('.phone-bot-chip');
      if (chipEl) {
        if (!botMenuDesigner.menuButton) {
          simPreview = null;
          simBackStack = [];
          botMenuDesigner.menuButton = true;
          botMenuDesigner.selected = null;
          paintPhone();
          paintInspector();
        }
        showContextMenu(x, y, [
          { label: '✏️ 编辑按钮标题', run: () => { const inp = inspectorMount.querySelector('[aria-label="按钮标题"]'); if (inp) { inp.focus(); inp.select(); } } },
          { label: '🌐 打开 MiniApp', run: openBotMenuButton },
          { label: '↩ 恢复默认标题', run: () => { const d = '{英文}发现'; menuButtonTemplate = d; const inp = inspectorMount.querySelector('[aria-label="按钮标题"]'); if (inp) inp.value = d; const chip = phoneMount.querySelector('.phone-bot-chip'); if (chip) chip.textContent = botMenuButtonLabel(); paintInspector(); scheduleMenuButtonSave(d); } },
        ]);
        return;
      }
      const btnEl = e.target.closest('.phone-kb-btn[data-id]');
      if (btnEl) {
        const id = Number(btnEl.dataset.id);
        const node = byId.get(id);
        if (node) {
          if (Number(botMenuDesigner.selected) !== id) selectNode(id);
          const items = [
            { label: '＋ 在右侧添加按钮', run: () => addSibling('right') },
            { label: '＋ 在下方创建按钮', run: () => addSibling('below') },
            { label: '＋ 创建内部按钮', run: () => addChildToNode(id) },
          ];
          if (nodeHasPage(node)) items.push({ label: '👁 打开此页面', run: () => executeDesignerNodeClick(node) });
          items.push({ label: '👯 复制按钮', run: duplicateNode });
          items.push({
            label: node.enabled === false ? '✅ 启用按钮（TG 将下发）' : '⏸ 停用按钮（TG 不下发）',
            run: async () => { node.enabled = node.enabled === false; await persistNode(id); paintAll(); },
          });
          items.push({
            label: `👁 可见范围：${node.visibility === 'private' ? '仅私聊' : '全部'}（点击切换）`,
            run: async () => { node.visibility = node.visibility === 'private' ? 'all' : 'private'; await persistNode(id); paintAll(); },
          });
          if (isContainer(node)) items.push({ label: '↳ 打开此层', run: () => openNode(node) });
          if (fresh.validPath.length) items.push({ label: '↩ 返回上一级', run: goUp });
          if (fresh.validPath.length) items.push({ label: '⌂ 回到根菜单', run: goRoot });
          items.push({ label: '🗑 删除按钮', danger: true, run: confirmDeleteSelected });
          showContextMenu(x, y, items);
          return;
        }
      }
      const realEl = e.target.closest('.phone-kb-btn.is-real');
      if (realEl) {
        const payload = realEl._botBtn || {};
        const b = payload.b || {};
        const act = parseActionCallback(b.callback);
        const items = [{ label: 'ℹ️ Telegram 真实按钮（点击执行 / 实时渲染）', run: () => {} }];
        if (act) items.push({ label: `👁 实时预览能力 · ${act.cap}`, run: () => openCapabilityPreview(act.cap, act.args, b.text) });
        if (payload.navId != null) items.push({ label: '↪ 打开对应菜单节点', run: () => realButtonClick(b, payload.navId) });
        if (b.kind === 'url' || b.kind === 'webapp') items.push({ label: '🔗 打开链接', run: () => realButtonClick(b, payload.navId) });
        showContextMenu(x, y, items);
        return;
      }
      const textArea = e.target.closest('.phone-text-area');
      if (textArea) {
        const items = [
          { label: '＋ 在当前层下方创建按钮', run: () => addSibling('below') },
        ];
        if (fresh.currentPage) items.push({ label: `＋ 为「${fresh.currentPage.label}」创建内部按钮`, run: () => addChildToNode(fresh.currentPage.id) });
        if (fresh.validPath.length) items.push({ label: '↩ 返回上一级', run: goUp });
        if (fresh.validPath.length) items.push({ label: '⌂ 回到根菜单', run: goRoot });
        showContextMenu(x, y, items);
        return;
      }
      const emptyItems = [{ label: '＋ 在当前层创建按钮（整行）', run: () => addSibling('below') }];
      if (fresh.currentPage) emptyItems.push({ label: `＋ 为「${fresh.currentPage.label}」创建内部按钮`, run: () => addChildToNode(fresh.currentPage.id) });
      if (fresh.validPath.length) {
        emptyItems.push({ label: '↩ 返回上一级', run: goUp });
        emptyItems.push({ label: '⌂ 回到根菜单', run: goRoot });
      }
      showContextMenu(x, y, emptyItems);
    });

    phoneMount.replaceChildren(h('div', { class: 'phone-shell' }, screen));
    if (simPreview && simPreview.kind === 'message') {
      requestAnimationFrame(() => {
        const chatEl = phoneMount.querySelector('.phone-chat');
        if (chatEl) chatEl.scrollTop = chatEl.scrollHeight;
      });
    }
  };

  let helpPop = null;
  const closeHelpPop = () => {
    if (helpPop) { helpPop.remove(); helpPop = null; }
  };
  const showHelpPop = (anchor, text) => {
    closeHelpPop();
    if (!text) return;
    const pop = h('div', { class: 'bot-help-pop', role: 'tooltip', text });
    document.body.append(pop);
    const rect = anchor.getBoundingClientRect();
    const pr = pop.getBoundingClientRect();
    pop.style.left = `${Math.max(8, Math.min(window.innerWidth - pr.width - 8, rect.left))}px`;
    pop.style.top = `${Math.min(window.innerHeight - pr.height - 8, rect.bottom + 6)}px`;
    helpPop = pop;
    setTimeout(() => {
      document.addEventListener('click', closeHelpPop, { capture: true, once: true });
      const onKey = (e) => { if (e.key === 'Escape') { closeHelpPop(); document.removeEventListener('keydown', onKey, true); } };
      document.addEventListener('keydown', onKey, true);
    }, 0);
  };
  const helpDot = (text) => {
    const b = h('button', { type: 'button', class: 'bot-help-dot', text: '?', 'aria-label': '查看说明', title: '帮助' });
    b.addEventListener('click', (e) => {
      e.stopPropagation();
      if (helpPop && helpPop._owner === b) { closeHelpPop(); return; }
      showHelpPop(b, text);
      if (helpPop) helpPop._owner = b;
    });
    return b;
  };
  const sectionTitle = (title, helpText) => h('div', { class: 'bot-section-title' },
    h('span', { text: title }),
    helpText ? helpDot(helpText) : null);

  const BOT_VAR_CLASS = { '品牌': 'var-brand', '英文': 'var-latin', '频道': 'var-channel', '备用': 'var-backup' };
  const botTokenCanon = (key) => {
    const k = String(key || '').trim();
    if (k === 'brand') return '品牌';
    if (k === 'latin') return '英文';
    if (k === 'channel') return '频道';
    if (k === 'backup') return '备用';
    return k;
  };
  const botVarMap = () => {
    const map = new Map();
    for (const v of BOT_BRAND_VARS) {
      const key = v.token.slice(1, -1);
      map.set(key, { key, label: v.label, description: '系统设置 → 品牌配置', kind: 'config' });
    }
    for (const v of ((BOT_SCHEMA.body_vars && BOT_SCHEMA.body_vars.dynamic) || [])) {
      map.set(v.key, { ...v, kind: 'dynamic' });
    }
    return map;
  };
  const botDynamicVarsFor = (templateKey) => {
    if (!templateKey) return [];
    const dyn = (BOT_SCHEMA.body_vars && BOT_SCHEMA.body_vars.dynamic) || [];
    return dyn.filter((v) => Array.isArray(v.templates) && v.templates.includes(templateKey));
  };
  const templateKeyForNode = (node) => {
    if (!node) return '';
    const p = node.payload && typeof node.payload === 'object' ? node.payload : {};
    switch (node.kind) {
      case 'submenu': return 'submenu';
      case 'builtin': {
        const page = String(p.page || '');
        return page === 'earn_invite' ? 'me_invite' : page;
      }
      case 'hot_keywords': return 'hot_keywords';
      case 'category_list': return 'category_list';
      case 'ranking_index': return 'ranking_index';
      case 'ranking_board': return 'ranking_board';
      case 'page': return 'help';
      case 'action':
        if (p.action === 'me') return 'me_overview';
        if (p.action === 'earn') return 'earn';
        if (p.action === 'group_manage') return 'me_assets_group';
        if (p.action === 'channel_manage') return 'me_assets_channel';
        return '';
      default: return '';
    }
  };

  const botConfigValue = (key) => {
    const b = BOT_SCHEMA.brand || currentBrandState() || {};
    switch (key) {
      case '品牌': return String(b.name || '');
      case '英文': return String(b.latin || '');
      case '频道': return String(b.official_channel || '');
      case '备用': return String(b.backup_bot || '');
      default: return '';
    }
  };
  const botConfigValueMap = () => {
    const out = {};
    for (const v of BOT_BRAND_VARS) {
      const key = v.token.slice(1, -1);
      out[key] = botConfigValue(key);
    }
    return out;
  };

  /** 行内 Token 编辑器：普通文字可编辑；{变量} 为不可编辑原子胶囊（显示变量当前内容，未配置/无结果时显示变量定义名）。 */
  const makeTokenEditor = ({ value = '', placeholder = '', ariaLabel = '页面正文', onInput, onBlur } = {}) => {
    const varMap = botVarMap();
    const varValues = new Map(Object.entries(botConfigValueMap()));
    const editor = h('div', {
      class: 'bot-token-editor',
      contenteditable: 'true',
      role: 'textbox',
      'aria-multiline': 'true',
      'aria-label': ariaLabel,
      'data-placeholder': placeholder || '',
      spellcheck: 'false',
    });
    const wrap = h('div', { class: 'bot-body-editor' }, editor);
    let composing = false;
    let savedRange = null;

    const tokenDisplayText = (key) => {
      const raw = varValues.get(key);
      const text = botMenuPlainText(String(raw == null ? '' : raw));
      if (!text.trim()) return key;
      return text.replace(/\n{3,}/g, '\n\n');
    };
    const decorateToken = (span) => {
      const key = span.dataset.token || '';
      const spec = varMap.get(key);
      const raw = botMenuPlainText(String(varValues.get(key) == null ? '' : varValues.get(key))).trim();
      span.textContent = tokenDisplayText(key);
      span.title = `${spec ? (spec.label || key) + ' · ' + key : key}${spec && spec.description ? ' · ' + spec.description : ''}${raw ? ' · 当前内容：' + (raw.length > 120 ? raw.slice(0, 120) + '…' : raw) : ' · 未配置 / 暂无内容'}`;
    };
    const tokenSpan = (rawKey) => {
      const canonical = botTokenCanon(rawKey);
      const spec = varMap.get(canonical);
      const span = document.createElement('span');
      const cls = spec && spec.kind === 'dynamic' ? 'var-dynamic' : (BOT_VAR_CLASS[canonical] || 'var-config');
      span.className = `bot-token ${cls}`;
      span.setAttribute('contenteditable', 'false');
      span.dataset.token = canonical;
      decorateToken(span);
      return span;
    };
    const TG_EDITOR_TAGS = {
      b: { dom: 'strong', group: 'b' },
      strong: { dom: 'strong', group: 'b' },
      i: { dom: 'em', group: 'i' },
      em: { dom: 'em', group: 'i' },
      u: { dom: 'u', group: 'u' },
      s: { dom: 's', group: 's' },
      strike: { dom: 's', group: 's' },
      del: { dom: 's', group: 's' },
      code: { dom: 'code', group: 'code' },
      pre: { dom: 'pre', group: 'pre' },
      blockquote: { dom: 'blockquote', group: 'blockquote' },
      a: { dom: 'a', group: 'a' },
    };
    const escapeTgText = (txt) => String(txt).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
    const escapeTgAttr = (txt) => String(txt).replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
    const appendPlainText = (container, text) => {
      const decoded = decodeTelegramEntities(String(text == null ? '' : text));
      if (decoded) container.append(document.createTextNode(decoded));
    };
    // 解析 Telegram HTML 标签为行内格式 DOM（加粗/斜体/等宽/下划线/删除线/链接/换行），
    // 同时把 {变量} 解析为不可编辑 token；未知标签按普通文字显示，保存时自动转义。
    const appendParsed = (parent, text) => {
      const str = String(text == null ? '' : text).replace(/\r\n/g, '\n');
      const stack = [{ group: '', el: parent }];
      const cur = () => stack[stack.length - 1].el;
      let i = 0;
      while (i < str.length) {
        const rest = str.slice(i);
        const special = rest.search(/[<{]/);
        if (special < 0) { appendPlainText(cur(), rest); break; }
        if (special > 0) { appendPlainText(cur(), rest.slice(0, special)); i += special; continue; }
        if (str[i] === '<') {
          const tm = /^<(\/?)([a-zA-Z0-9]+)([^>]*)>/.exec(rest);
          if (tm) {
            const closing = tm[1] === '/';
            const rawTag = tm[2].toLowerCase();
            if (rawTag === 'br') {
              cur().append(document.createElement('br'));
              i += tm[0].length;
              continue;
            }
            const spec = TG_EDITOR_TAGS[rawTag];
            if (spec) {
              i += tm[0].length;
              if (!closing) {
                const el = document.createElement(spec.dom);
                if (rawTag === 'a') {
                  const hm = /href\s*=\s*["']([^"']+)["']/i.exec(tm[3] || '');
                  const href = hm ? safeUrl(hm[1]) : null;
                  if (href) {
                    el.setAttribute('href', href);
                    el.setAttribute('target', '_blank');
                    el.setAttribute('rel', 'noopener noreferrer');
                  }
                }
                cur().append(el);
                stack.push({ group: spec.group, el });
              } else {
                for (let k = stack.length - 1; k >= 1; k -= 1) {
                  if (stack[k].group === spec.group) { stack.length = k; break; }
                }
              }
              continue;
            }
          }
          appendPlainText(cur(), '<');
          i += 1;
          continue;
        }
        const tm = /^\{([^{}\n]{1,32})\}/.exec(rest);
        if (tm) {
          const canonical = botTokenCanon(tm[1]);
          if (varMap.has(canonical)) {
            cur().append(tokenSpan(canonical));
            i += tm[0].length;
            continue;
          }
        }
        appendPlainText(cur(), '{');
        i += 1;
      }
    };
    const serializeChildren = (node) => {
      let out = '';
      for (const child of node.childNodes) {
        if (child.nodeType === Node.TEXT_NODE) {
          const raw = (child.nodeValue || '').replace(/\u200b/g, '').replace(/\u00a0/g, ' ');
          out += escapeTgText(raw);
        } else if (child.nodeType === Node.ELEMENT_NODE) {
          if (child.classList.contains('bot-token')) {
            out += '{' + (child.dataset.token || child.textContent || '') + '}';
          } else if (child.tagName === 'BR') {
            out += '<br>';
          } else if (child.tagName === 'STRONG' || child.tagName === 'B') {
            out += '<b>' + serializeChildren(child) + '</b>';
          } else if (child.tagName === 'EM' || child.tagName === 'I') {
            out += '<i>' + serializeChildren(child) + '</i>';
          } else if (child.tagName === 'U') {
            out += '<u>' + serializeChildren(child) + '</u>';
          } else if (child.tagName === 'S' || child.tagName === 'STRIKE' || child.tagName === 'DEL') {
            out += '<s>' + serializeChildren(child) + '</s>';
          } else if (child.tagName === 'CODE') {
            out += '<code>' + serializeChildren(child) + '</code>';
          } else if (child.tagName === 'PRE') {
            out += '<pre>' + serializeChildren(child) + '</pre>';
          } else if (child.tagName === 'BLOCKQUOTE') {
            out += '<blockquote>' + serializeChildren(child) + '</blockquote>';
          } else if (child.tagName === 'A') {
            const href = escapeTgAttr(child.getAttribute('href') || '');
            out += `<a href="${href}">${serializeChildren(child)}</a>`;
          } else {
            const isBlock = child.tagName === 'DIV' || child.tagName === 'P';
            if (isBlock && out && !out.endsWith('\n')) out += '\n';
            out += serializeChildren(child);
          }
        }
      }
      return out;
    };
    const serialize = () => serializeChildren(editor);
    const syncEmpty = () => editor.classList.toggle('is-empty', serialize().length === 0);
    const emit = () => {
      syncEmpty();
      if (onInput) onInput(serialize());
    };
    const saveSelection = () => {
      const sel = window.getSelection();
      if (!sel || !sel.rangeCount) return;
      const r = sel.getRangeAt(0);
      if (editor.contains(r.startContainer) && editor.contains(r.endContainer)) savedRange = r.cloneRange();
    };
    const currentRange = () => {
      const sel = window.getSelection();
      if (sel && sel.rangeCount) {
        const r = sel.getRangeAt(0);
        if (editor.contains(r.startContainer) && editor.contains(r.endContainer)) return r.cloneRange();
      }
      if (savedRange && editor.contains(savedRange.startContainer)) return savedRange.cloneRange();
      const end = document.createRange();
      end.selectNodeContents(editor);
      end.collapse(false);
      return end;
    };
    const setCaretAfter = (node) => {
      const sel = window.getSelection();
      if (!sel) return;
      sel.removeAllRanges();
      const r = document.createRange();
      if (node && node.parentNode) r.setStartAfter(node);
      else { r.selectNodeContents(editor); r.collapse(false); }
      r.collapse(true);
      sel.addRange(r);
      savedRange = r.cloneRange();
    };
    const insertText = (text) => {
      if (!text) return;
      const r = currentRange();
      r.deleteContents();
      const tn = document.createTextNode(String(text).replace(/\r\n/g, '\n'));
      r.insertNode(tn);
      editor.focus();
      setCaretAfter(tn);
      emit();
    };
    const insertParsedText = (text) => {
      const raw = String(text || '').replace(/\r\n/g, '\n');
      if (!raw) return;
      const r = currentRange();
      r.deleteContents();
      const frag = document.createDocumentFragment();
      appendParsed(frag, raw);
      const nodes = Array.from(frag.childNodes);
      r.insertNode(frag);
      editor.focus();
      if (nodes.length) setCaretAfter(nodes[nodes.length - 1]);
      emit();
    };
    const insertToken = (rawKey) => {
      const canonical = botTokenCanon(rawKey);
      if (!canonical) return;
      const r = currentRange();
      r.deleteContents();
      const span = tokenSpan(canonical);
      r.insertNode(span);
      const zw = document.createTextNode('\u200b');
      span.after(zw);
      editor.focus();
      setCaretAfter(zw);
      emit();
    };
    const removeAdjacentToken = (direction) => {
      const sel = window.getSelection();
      if (!sel || !sel.rangeCount) return false;
      const r = sel.getRangeAt(0);
      if (!r.collapsed || !editor.contains(r.startContainer)) return false;
      const sc = r.startContainer;
      const so = r.startOffset;
      let cand = null;
      if (sc.nodeType === Node.TEXT_NODE) {
        if (direction === 'back' && so === 0) {
          let sib = sc.previousSibling;
          while (sib && sib.nodeType === Node.TEXT_NODE && !(sib.nodeValue || '').replace(/\u200b/g, '')) sib = sib.previousSibling;
          if (sib && sib.nodeType === Node.ELEMENT_NODE && sib.classList.contains('bot-token')) cand = sib;
        } else if (direction === 'fwd' && so === (sc.nodeValue || '').length) {
          let sib = sc.nextSibling;
          while (sib && sib.nodeType === Node.TEXT_NODE && !(sib.nodeValue || '').replace(/\u200b/g, '')) sib = sib.nextSibling;
          if (sib && sib.nodeType === Node.ELEMENT_NODE && sib.classList.contains('bot-token')) cand = sib;
        }
      } else if (sc === editor) {
        const idx = direction === 'back' ? so - 1 : so;
        const sib = editor.childNodes[idx];
        if (sib && sib.nodeType === Node.ELEMENT_NODE && sib.classList.contains('bot-token')) cand = sib;
      }
      if (!cand) return false;
      const next = cand.nextSibling;
      if (next && next.nodeType === Node.TEXT_NODE && !(next.nodeValue || '').replace(/\u200b/g, '')) next.remove();
      const marker = document.createTextNode('\u200b');
      cand.replaceWith(marker);
      setCaretAfter(marker);
      emit();
      return true;
    };
    const setValue = (v) => {
      editor.replaceChildren();
      appendParsed(editor, v == null ? '' : String(v));
      syncEmpty();
      savedRange = null;
    };
    editor.addEventListener('keydown', (e) => {
      if (e.isComposing || composing) return;
      if (e.key === 'Enter') {
        e.preventDefault();
        insertText('\n');
      } else if (e.key === 'Backspace') {
        if (removeAdjacentToken('back')) e.preventDefault();
      } else if (e.key === 'Delete') {
        if (removeAdjacentToken('fwd')) e.preventDefault();
      }
    });
    editor.addEventListener('paste', (e) => {
      e.preventDefault();
      const text = ((e.clipboardData || window.clipboardData) && (e.clipboardData || window.clipboardData).getData('text/plain')) || '';
      if (text) insertParsedText(text);
    });
    editor.addEventListener('compositionstart', () => { composing = true; });
    editor.addEventListener('compositionend', () => { composing = false; saveSelection(); emit(); });
    editor.addEventListener('input', () => { if (composing) return; saveSelection(); emit(); });
    editor.addEventListener('keyup', saveSelection);
    editor.addEventListener('mouseup', saveSelection);
    editor.addEventListener('focus', saveSelection);
    editor.addEventListener('blur', () => { saveSelection(); if (onBlur) onBlur(serialize()); });
    editor.addEventListener('drop', (e) => e.preventDefault());
    setValue(value);
    const setVarValues = (values) => {
      if (!values) return;
      for (const [k, v] of Object.entries(values)) {
        varValues.set(botTokenCanon(k), String(v == null ? '' : v));
      }
      editor.querySelectorAll('.bot-token').forEach((span) => decorateToken(span));
    };
    return {
      wrap,
      el: editor,
      setValue,
      getValue: serialize,
      insertToken,
      setVarValues,
      focus: () => editor.focus(),
      setPlaceholder: (text) => editor.setAttribute('data-placeholder', text || ''),
    };
  };

  /** 底部变量栏：配置变量色块（有配置显示内容，无配置显示变量名） + ＋ 动态变量 弹出列表（定义名 + 说明）。 */
  const makeVarBar = (editor, templateKey) => {
    const dynVars = templateKey ? botDynamicVarsFor(templateKey) : [];
    let popOpen = false;
    let popEl = null;
    let trigger = null;
    const onDocClick = (e) => { if (popEl && !popEl.contains(e.target) && e.target !== trigger) closePop(); };
    const onDocEsc = (e) => { if (e.key === 'Escape') closePop(); };
    const closePop = () => {
      if (!popOpen) return;
      popOpen = false;
      if (popEl) popEl.hidden = true;
      if (trigger) trigger.setAttribute('aria-expanded', 'false');
      document.removeEventListener('click', onDocClick, true);
      document.removeEventListener('keydown', onDocEsc, true);
    };
    const openPop = () => {
      if (!popEl) return;
      popOpen = true;
      popEl.hidden = false;
      if (trigger) trigger.setAttribute('aria-expanded', 'true');
      setTimeout(() => {
        document.addEventListener('click', onDocClick, true);
        document.addEventListener('keydown', onDocEsc, true);
      }, 0);
    };
    const configChips = BOT_BRAND_VARS.map((v) => {
      const key = v.token.slice(1, -1);
      const value = botConfigValue(key).trim();
      const label = value || v.token;
      return h('button', {
        type: 'button', class: `bot-var-chip ${v.cls}`,
        title: `插入变量 {${key}}（${v.label}）${value ? ' · 当前内容：' + value : ' · 未配置，显示变量名'}`,
        text: label.length > 20 ? label.slice(0, 20) + '…' : label,
        onmousedown: (e) => e.preventDefault(),
        onclick: () => editor.insertToken(key),
      });
    });
    if (dynVars.length) {
      trigger = h('button', {
        type: 'button', class: 'bot-var-chip bot-dyn-trigger', text: '＋ 动态变量',
        title: '插入当前页面的动态变量（由实时数据填充，不可编辑）',
        'aria-haspopup': 'listbox', 'aria-expanded': 'false',
        onmousedown: (e) => e.preventDefault(),
        onclick: (e) => { e.stopPropagation(); if (popOpen) closePop(); else openPop(); },
      });
      popEl = h('div', { class: 'bot-dyn-pop', role: 'listbox', 'aria-label': '动态变量列表', hidden: true },
        dynVars.map((v) => h('button', {
          type: 'button', class: 'bot-dyn-item', role: 'option', title: v.description || '',
          onmousedown: (e) => e.preventDefault(),
          onclick: () => { editor.insertToken(v.key); closePop(); },
        },
          h('span', { class: 'bot-token var-dynamic bot-dyn-token', text: v.key }),
          h('span', { class: 'bot-dyn-desc', text: v.description || v.label || '' }))));
    }
    return h('div', { class: 'bot-var-bar' },
      h('div', { class: 'bot-var-chips' }, ...configChips, trigger),
      popEl);
  };

  const targetValueOf = (node) => {
    if (!node) return 'submenu';
    const p = node.payload && typeof node.payload === 'object' ? node.payload : {};
    switch (node.kind) {
      case 'builtin': return `builtin:${p.page || ''}`;
      case 'ranking_board': return `ranking_board:${p.board || ''}`;
      case 'action': return `action:${p.action || ''}`;
      case 'capability': return `capability:${p.capability || ''}`;
      case 'hot_keywords':
      case 'category_list':
      case 'ranking_index': return `special:${node.kind}`;
      case 'page': return 'page:help';
      default: return 'submenu';
    }
  };

  const setNodeTarget = (node, value, mode) => {
    const keepMode = mode === 'new_message' ? { mode: 'new_message' } : {};
    if (value === 'submenu') {
      node.kind = 'submenu';
      node.payload = { ...keepMode };
      return;
    }
    const idx = value.indexOf(':');
    const kind = idx < 0 ? value : value.slice(0, idx);
    const key = idx < 0 ? '' : value.slice(idx + 1);
    if (kind === 'capability') {
      const prevArgs = node.payload && node.payload.capability === key ? (node.payload.args || '') : '';
      node.kind = 'capability';
      node.payload = { capability: key, args: prevArgs, ...keepMode };
    } else if (kind === 'builtin') {
      node.kind = 'builtin';
      node.payload = { page: key, ...keepMode };
    } else if (kind === 'ranking_board') {
      node.kind = 'ranking_board';
      node.payload = { board: key, ...keepMode };
    } else if (kind === 'action') {
      node.kind = 'action';
      node.payload = { action: key, ...keepMode };
    } else if (kind === 'special') {
      node.kind = key;
      node.payload = { ...keepMode };
    } else if (kind === 'page') {
      node.kind = 'page';
      node.payload = { page: 'help', ...keepMode };
    } else {
      node.kind = 'submenu';
      node.payload = { ...keepMode };
    }
  };

  const targetOptionData = (node) => {
    const current = targetValueOf(node);
    const out = [];
    const addGroup = (group, items) => { for (const it of items) out.push({ ...it, group }); };
    addGroup('自定义', [
      { value: 'submenu', label: '💬 自定义子菜单（正文 + 子按钮）', desc: `自定义正文 + 子按钮（${node ? childrenOf(Number(node.id)).length : 0}）` },
    ]);
    const capGroups = new Map();
    for (const c of (BOT_SCHEMA.capabilities || [])) {
      if (!capGroups.has(c.group)) capGroups.set(c.group, []);
      capGroups.get(c.group).push(c);
    }
    for (const [groupName, list] of capGroups) {
      list.sort((a, b) => (a.status === b.status ? String(a.title).localeCompare(String(b.title)) : (a.status === 'ready' ? -1 : 1)));
      addGroup(`能力 · ${groupName}`, list.map((c) => ({
        value: `capability:${c.id}`,
        label: `${c.status === 'ready' ? '🟢' : '⚪'} ${c.title} · ${c.id}${c.status === 'planned' ? '（筹备中）' : ''}`,
        desc: `能力 · ${groupName} · ${c.status === 'ready' ? 'Ready' : 'Planned'} · a:${c.id}`,
      })));
    }
    const pageGroups = new Map();
    for (const p of (BOT_SCHEMA.builtin_pages || [])) {
      if (!pageGroups.has(p.group)) pageGroups.set(p.group, []);
      pageGroups.get(p.group).push(p);
    }
    for (const [groupName, list] of pageGroups) {
      addGroup(`内置页面 · ${groupName}`, list.map((p) => ({
        value: `builtin:${p.key}`,
        label: `📄 ${p.title} · ${p.key}`,
        desc: `内置页面 · ${groupName}${p.description ? ' · ' + p.description : ''}`,
      })));
    }
    addGroup('榜单', (BOT_SCHEMA.boards || []).map((b) => ({
      value: `ranking_board:${b.key}`, label: `🏆 ${b.title} · ${b.key}`, desc: `指定榜单 · ${b.key} · 实时快照`,
    })));
    addGroup('快捷动作', (BOT_SCHEMA.actions || []).map((a) => ({
      value: `action:${a.id}`, label: `⚡ ${a.title} · ${a.id}`, desc: `快捷动作 · ${a.description || a.id}`,
    })));
    addGroup('内置特殊页', (BOT_SCHEMA.special_kinds || []).map((sp) => ({
      value: `special:${sp.kind}`, label: `🧩 ${sp.title}`, desc: sp.description || '内置特殊页',
    })));
    if (node && node.kind === 'page') {
      addGroup('兼容', [{ value: 'page:help', label: '旧版帮助页 · page', desc: '旧版帮助页 · 迁移兼容' }]);
    }
    const known = new Set(out.map((o) => o.value));
    if (current && !known.has(current)) {
      addGroup('当前值', [{ value: current, label: `⚠️ ${current}`, desc: '未识别的目标值' }]);
    }
    return out;
  };

  /** 可搜索下拉：触发器 + 搜索框 + 分组筛选列表（动作目标过多，展开后必须可搜索）。 */
  const createSearchableSelect = ({ options, value, onChange, ariaLabel = '选择', placeholder = '搜索…' }) => {
    let opts = (options || []).slice();
    let cur = value;
    const valueEl = h('span', { class: 'bot-ss-value' });
    const caret = h('span', { class: 'bot-ss-caret', text: '▾' });
    const btn = h('button', {
      type: 'button', class: 'bot-ss-trigger', 'aria-label': ariaLabel,
      'aria-haspopup': 'listbox', 'aria-expanded': 'false',
    }, valueEl, caret);
    const search = h('input', {
      type: 'text', class: 'bot-ss-search', placeholder, 'aria-label': `${ariaLabel}搜索`, autocomplete: 'off',
    });
    const list = h('div', { class: 'bot-ss-list', role: 'listbox', 'aria-label': ariaLabel });
    const pop = h('div', { class: 'bot-ss-pop', hidden: true }, search, list);
    const el = h('div', { class: 'bot-ss' }, btn, pop);
    const syncLabel = () => {
      const hit = opts.find((o) => o.value === cur);
      valueEl.replaceChildren();
      if (!hit) {
        valueEl.append(h('span', { class: 'bot-ss-label', text: cur || '请选择' }));
        btn.title = '';
        return;
      }
      valueEl.append(h('span', { class: 'bot-ss-label', text: hit.label }));
      if (hit.desc) valueEl.append(h('span', { class: 'bot-ss-desc', text: hit.desc }));
      btn.title = [hit.group, hit.label, hit.desc].filter(Boolean).join(' · ');
    };
    const renderList = () => {
      const q = search.value.trim().toLowerCase();
      const shown = q
        ? opts.filter((o) => `${o.label} ${o.value} ${o.group}`.toLowerCase().includes(q))
        : opts;
      list.replaceChildren();
      if (!shown.length) {
        list.append(h('div', { class: 'bot-ss-empty', text: '没有匹配项' }));
        return;
      }
      let lastGroup = null;
      for (const o of shown) {
        if (o.group !== lastGroup) {
          lastGroup = o.group;
          list.append(h('div', { class: 'bot-ss-group', text: o.group }));
        }
        list.append(h('button', {
          type: 'button', class: `bot-ss-option${o.value === cur ? ' is-selected' : ''}`, role: 'option', dataset: { value: o.value },
          title: o.desc ? `${o.label} · ${o.desc}` : o.label,
          text: o.label,
          onclick: () => {
            cur = o.value;
            syncLabel();
            close();
            if (onChange) onChange(cur);
          },
        }));
      }
    };
    const close = () => {
      if (pop.hidden) return;
      pop.hidden = true;
      btn.setAttribute('aria-expanded', 'false');
      document.removeEventListener('click', onDocClick, true);
    };
    const onDocClick = (e) => { if (!el.contains(e.target)) close(); };
    const open = () => {
      if (!pop.hidden) return;
      const r = btn.getBoundingClientRect();
      const width = Math.max(r.width, 300);
      const spaceBelow = window.innerHeight - r.bottom - 14;
      const maxH = Math.max(150, Math.min(360, spaceBelow));
      pop.style.left = `${Math.min(window.innerWidth - width - 8, Math.max(8, r.left))}px`;
      pop.style.top = `${r.bottom + 4}px`;
      pop.style.width = `${width}px`;
      pop.style.maxHeight = `${maxH}px`;
      pop.hidden = false;
      btn.setAttribute('aria-expanded', 'true');
      search.value = '';
      renderList();
      setTimeout(() => { try { search.focus(); } catch (_) { /* ignore */ } }, 0);
      setTimeout(() => document.addEventListener('click', onDocClick, true), 0);
    };
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      if (pop.hidden) open(); else close();
    });
    search.addEventListener('input', () => { renderList(); });
    search.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') { e.preventDefault(); close(); btn.focus(); }
      else if (e.key === 'Enter') {
        e.preventDefault();
        const first = list.querySelector('.bot-ss-option');
        if (first) first.click();
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        const first = list.querySelector('.bot-ss-option');
        if (first) first.focus();
      }
    });
    list.addEventListener('keydown', (e) => {
      const items = Array.from(list.querySelectorAll('.bot-ss-option'));
      const idx = items.indexOf(document.activeElement);
      if (e.key === 'ArrowDown') { e.preventDefault(); if (items[idx + 1]) items[idx + 1].focus(); }
      else if (e.key === 'ArrowUp') { e.preventDefault(); if (idx > 0) items[idx - 1].focus(); else search.focus(); }
      else if (e.key === 'Escape') { e.preventDefault(); close(); btn.focus(); }
    });
    syncLabel();
    return {
      el,
      close,
      getValue: () => cur,
      setValue: (v) => { cur = v; syncLabel(); },
      setOptions: (next) => { opts = (next || []).slice(); syncLabel(); if (!pop.hidden) renderList(); },
    };
  };
  const paintInspector = () => {
    const view = resolveView();
    let bodyDirty = false;
    let bodySeq = 0;
    if (profileOpen) {
      const data = profileData || {};
      const limits = data.limits || { name: 64, short_description: 120, description: 512 };
      const defaults = data.defaults || {};
      const statusEl = h('span', { class: `menu-autosave ${saveState.tone}`.trim(), text: saveState.text });
      saveStatusEl = statusEl;
      const nameCount = h('span', { class: 'bot-char-count', text: `${String(profileForm.name || '').length}/${limits.name}` });
      const nameInput = h('input', {
        type: 'text', value: botMenuLocalizeTokens(profileForm.name || ''), maxlength: limits.name,
        placeholder: defaults.name ? botMenuLocalizeTokens(defaults.name) : '{英文}{品牌}', 'aria-label': 'Bot 名称',
      });
      nameInput.addEventListener('input', () => {
        profileForm.name = nameInput.value;
        nameCount.textContent = `${nameInput.value.length}/${limits.name}`;
        paintPhone();
        scheduleBotProfileSave();
      });
      const shortEditor = makeTokenEditor({
        value: botMenuLocalizeTokens(profileForm.short_description || ''),
        ariaLabel: '简介',
        placeholder: defaults.short_description ? botMenuLocalizeTokens(defaults.short_description) : 'Bot 资料页简介',
        onInput: (value) => {
          profileForm.short_description = value;
          shortCount.textContent = `${value.length}/${limits.short_description}`;
          paintPhone();
          scheduleBotProfileSave();
        },
      });
      const shortCount = h('span', { class: 'bot-char-count', text: `${String(profileForm.short_description || '').length}/${limits.short_description}` });
      const descEditor = makeTokenEditor({
        value: botMenuLocalizeTokens(profileForm.description || ''),
        ariaLabel: '描述',
        placeholder: defaults.description ? botMenuLocalizeTokens(defaults.description) : '首次打开聊天时的说明',
        onInput: (value) => {
          profileForm.description = value;
          descCount.textContent = `${value.length}/${limits.description}`;
          paintPhone();
          scheduleBotProfileSave();
        },
      });
      const descCount = h('span', { class: 'bot-char-count', text: `${String(profileForm.description || '').length}/${limits.description}` });
      const resetField = (key, editor, count, limit) => {
        const v = botMenuLocalizeTokens(defaults[key] || '');
        profileForm[key] = v;
        editor.setValue(v);
        count.textContent = `${v.length}/${limit}`;
        paintPhone();
        scheduleBotProfileSave();
      };
      const shortReset = h('button', { type: 'button', class: 'bot-link-btn', text: '恢复默认', onclick: () => resetField('short_description', shortEditor, shortCount, limits.short_description) });
      const descReset = h('button', { type: 'button', class: 'bot-link-btn', text: '恢复默认', onclick: () => resetField('description', descEditor, descCount, limits.description) });
      inspectorMount.replaceChildren(h('div', { class: 'bot-inspector-card' },
        h('div', { class: 'bot-inspector-head' },
          h('div', { class: 'bot-inspector-title-wrap' },
            h('div', { class: 'bot-inspector-kicker', text: 'Bot 资料 · setMyName / setMyShortDescription / setMyDescription' }),
            h('h3', { text: '资料页' })),
          statusEl),
        h('div', { class: 'bot-inspector-scroll' },
          h('div', { class: 'bot-inspector-section' },
            h('label', { class: 'field' },
              h('div', { class: 'bot-field-head' },
                h('span', { class: 'bot-field-label' }, 'Bot 名称', helpDot('Bot API setMyName（0–64 字符）：Bot 资料页与聊天标题显示的名称，支持 {品牌} {英文} 变量。头像、@username、主 Mini App（打开应用）只能由 @BotFather 修改。')),
                nameCount),
              nameInput)),
          h('div', { class: 'bot-inspector-section' },
            h('div', { class: 'bot-body-head' },
              sectionTitle('简介', 'Bot API setMyShortDescription（0–120 字符）：显示在 Bot 资料页的简介区域，支持品牌变量，点击下方色块插入。'),
              shortCount, shortReset),
            shortEditor.wrap, makeVarBar(shortEditor, '')),
          h('div', { class: 'bot-inspector-section is-grow' },
            h('div', { class: 'bot-body-head' },
              sectionTitle('描述', 'Bot API setMyDescription（0–512 字符）：用户首次打开与 Bot 的私聊时显示，支持品牌变量，点击下方色块插入。'),
              descCount, descReset),
            descEditor.wrap, makeVarBar(descEditor, '')))));
      return;
    }
    if (botMenuDesigner.menuButton) {
      const statusEl = h('span', { class: `menu-autosave ${saveState.tone}`.trim(), text: saveState.text });
      saveStatusEl = statusEl;
      const headerTitle = h('h3', { text: botMenuButtonLabel() || '左下角按钮' });
      const titleInput = h('input', {
        type: 'text', value: botMenuLocalizeTokens(currentMenuButtonTemplate()), maxlength: 64,
        placeholder: '{英文}发现', 'aria-label': '按钮标题',
      });
      const syncChip = () => {
        headerTitle.textContent = botMenuButtonLabel() || '左下角按钮';
        const chip = phoneMount.querySelector('.phone-bot-chip');
        if (chip) {
          chip.textContent = botMenuButtonLabel();
          chip.setAttribute('aria-label', `左下角按钮 ${botMenuButtonLabel()}`);
        }
      };
      titleInput.addEventListener('input', () => {
        scheduleMenuButtonSave(titleInput.value);
        syncChip();
      });
      const resetBtn = button('恢复默认', () => {
        const d = '{英文}发现';
        titleInput.value = d;
        scheduleMenuButtonSave(d);
        syncChip();
      }, 'btn btn-sm');
      inspectorMount.replaceChildren(h('div', { class: 'bot-inspector-card' },
        h('div', { class: 'bot-inspector-head' },
          h('div', { class: 'bot-inspector-title-wrap' },
            h('div', { class: 'bot-inspector-kicker', text: 'BotMenuButton · setChatMenuButton' }),
            headerTitle),
          statusEl),
        h('div', { class: 'bot-inspector-scroll' },
          h('div', { class: 'bot-inspector-section' },
            h('label', { class: 'field' },
              h('span', { class: 'bot-field-label' }, '按钮标题', helpDot('输入框左侧蓝色按钮的文案，支持 emoji 与品牌变量 {品牌} {英文} {频道} {备用}；对应 Telegram BotMenuButton（setChatMenuButton）的 text，保存到品牌配置 brand_menu_button。')),
              titleInput),
            h('div', { class: 'bot-target-row' },
              h('div', { class: 'field' },
                h('span', { class: 'bot-field-label' }, '点击后', helpDot('BotMenuButton 固定为 WebApp / MiniApp 类型：点击直接打开站内 MiniApp 入口 /feed；对应 Bot API setChatMenuButton（配置 HTTPS 公网地址后由后端下发）。')),
                h('div', { class: 'bot-target-meta' },
                  h('div', { class: 'bot-target-meta-head' },
                    h('b', { text: '📱 打开 MiniApp' }),
                    h('code', { class: 'bot-target-id', text: '/feed' }),
                    h('span', { class: 'muted', text: 'setChatMenuButton' }))))),
            h('div', { class: 'bot-profile-actions' }, resetBtn)))));
      return;
    }
    const sel = view.selected;
    if (!sel) {
      saveStatusEl = null;
      const defaultRootTpl = (BOT_SCHEMA.body_templates && BOT_SCHEMA.body_templates.root) || '';
      const defaultHintTpl = (BOT_SCHEMA.body_templates && BOT_SCHEMA.body_templates.start_hint) || '';
      const effectiveRootTpl = rootText.trim() ? rootText : defaultRootTpl;
      const effectiveHintTpl = rootHintText.trim() ? rootHintText : defaultHintTpl;
      let rootEditor;
      let hintEditor;
      const rootResetBtn = h('button', {
        type: 'button', class: 'bot-link-btn', text: '恢复默认',
        onclick: () => {
          rootEditor.setValue(botMenuLocalizeTokens(defaultRootTpl));
          scheduleRootSave('', rootHintText);
        },
      });
      rootEditor = makeTokenEditor({
        value: botMenuLocalizeTokens(effectiveRootTpl),
        ariaLabel: '根欢迎语',
        placeholder: '编辑 /start 欢迎语文案，或插入品牌变量…',
        onInput: (value) => {
          scheduleRootSave(value, rootHintText);
          paintPhone();
        },
        onBlur: () => {
          if (!rootEditor.getValue().trim() && defaultRootTpl) {
            rootEditor.setValue(botMenuLocalizeTokens(defaultRootTpl));
            paintPhone();
          }
        },
      });
      const hintResetBtn = h('button', {
        type: 'button', class: 'bot-link-btn', text: '恢复默认',
        onclick: () => {
          hintEditor.setValue(botMenuLocalizeTokens(defaultHintTpl));
          scheduleRootSave(rootText, '');
          paintPhone();
        },
      });
      hintEditor = makeTokenEditor({
        value: botMenuLocalizeTokens(effectiveHintTpl),
        ariaLabel: '输入框提示消息',
        placeholder: '第二条消息提示文案…',
        onInput: (value) => {
          scheduleRootSave(rootText, value);
          paintPhone();
        },
        onBlur: () => {
          if (!hintEditor.getValue().trim() && defaultHintTpl) {
            hintEditor.setValue(botMenuLocalizeTokens(defaultHintTpl));
            paintPhone();
          }
        },
      });
      hintEditor.el.classList.add('is-compact');
      const searchInput = h('input', { type: 'search', placeholder: '文案或 ID', 'aria-label': '快速定位按钮' });
      const resultsEl = h('div', { class: 'bot-quick-results' });
      const jumpTo = (node) => {
        simPreview = null;
        simBackStack = [];
        if (nodeHasPage(node)) { openNode(node); return; }
        const anc = ancestorsOf(node).slice(0, -1);
        botMenuDesigner.path = anc.map((n) => Number(n.id));
        botMenuDesigner.selected = Number(node.id);
        paintAll();
      };
      searchInput.addEventListener('input', () => {
        const q = searchInput.value.trim().toLowerCase();
        resultsEl.replaceChildren();
        if (!q) return;
        const hits = all.filter((n) => String(n.label || '').toLowerCase().includes(q) || String(n.icon || '').toLowerCase().includes(q) || String(n.id) === q).slice(0, 8);
        if (!hits.length) { resultsEl.append(h('div', { class: 'muted', text: '没有匹配的按钮' })); return; }
        for (const n of hits) {
          resultsEl.append(h('button', {
            type: 'button', class: 'bot-jump-item',
            text: `${botMenuLabel(n)} · #${n.id}`,
            onclick: () => jumpTo(n),
          }));
        }
      });
      inspectorMount.replaceChildren(h('div', { class: 'bot-inspector-card' },
        h('div', { class: 'bot-inspector-head' },
          h('div', { class: 'bot-inspector-title-wrap' },
            h('div', { class: 'bot-inspector-kicker', text: '页面设置' }),
            h('h3', { text: rootText.trim() ? '根菜单（自定义欢迎语）' : '根菜单' }))),
        h('div', { class: 'bot-inspector-scroll' },
          h('div', { class: 'bot-inspector-section is-grow' },
            h('div', { class: 'bot-body-head' },
              sectionTitle('第一条消息 · 根欢迎语', '触发 /start 时发送的第一条消息；支持 Telegram HTML；文字可自由编辑，品牌变量以彩色 token 嵌入（点击下方色块插入）；清空恢复内置欢迎语。'),
              rootResetBtn),
            rootEditor.wrap,
            makeVarBar(rootEditor, 'root')),
          h('div', { class: 'bot-inspector-section' },
            h('div', { class: 'bot-body-head' },
              sectionTitle('第二条消息 · 输入框提示', '紧随其后的第二条消息，携带 ReplyKeyboardMarkup（🏠 首页 / 🧭 发现 / 👤 我的）；清空恢复内置提示。'),
              hintResetBtn),
            hintEditor.wrap,
            makeVarBar(hintEditor, 'start_hint')),
          h('div', { class: 'bot-inspector-section bot-quick-section' },
            h('label', { class: 'field' },
              h('span', { class: 'bot-field-label' }, '快速定位按钮'),
              searchInput),
            resultsEl))));
      return;
    }

    const ancestors = ancestorsOf(sel);
    const pathText = ['/start', ...ancestors.map((n) => botMenuLabel(n))].join(' › ');
    const headerTitle = h('h3', { text: botMenuLabel(sel) || '（未命名）' });
    const kickerEl = h('div', { class: 'bot-inspector-kicker', text: `${botMenuKindLabel(sel.kind)} · #${sel.id}` });
    const statusEl = h('span', { class: `menu-autosave ${saveState.tone}`.trim(), text: saveState.text });
    saveStatusEl = statusEl;

    const refresh = (delay = 0) => {
      headerTitle.textContent = botMenuLabel(sel) || '（未命名）';
      kickerEl.textContent = `${botMenuKindLabel(sel.kind)} · #${sel.id}`;
      paintPhone();
      scheduleSave(sel.id, delay);
    };

    // ---- 1. 按钮标题：emoji + 文案共用一个输入框 ----
    const titleInput = h('input', {
      type: 'text', value: botMenuLabel(sel), maxlength: 48, placeholder: '🔹 按钮文案', 'aria-label': '按钮标题',
    });
    const syncTitle = (delay = 450) => {
      const parsed = parseBotMenuTitle(titleInput.value);
      sel.icon = parsed.icon;
      sel.label = parsed.label;
      headerTitle.textContent = botMenuLabel(sel) || '（未命名）';
      const el = phoneMount.querySelector(`.phone-kb-btn[data-id="${Number(sel.id)}"] .kb-label`);
      if (el) el.textContent = botMenuLabel(sel) || '（未命名）';
      scheduleSave(sel.id, delay);
    };
    titleInput.addEventListener('input', () => syncTitle());
    titleInput.addEventListener('change', () => syncTitle(0));

    // ---- 2. 点击后：触发方式与标题同行；动作目标独占一行且可搜索 ----
    const modeSel = h('select', { 'aria-label': '点击后行为' },
      (BOT_SCHEMA.click_modes || []).map((m) => h('option', {
        value: m.id, selected: botMenuModeOf(sel) === m.id, text: m.title,
      })));
    const targetSelect = createSearchableSelect({
      options: targetOptionData(sel),
      value: targetValueOf(sel),
      ariaLabel: '动作目标',
      placeholder: '搜索能力 / 页面 / 榜单 / 动作…',
      onChange: (value) => {
        setNodeTarget(sel, value, modeSel.value);
        renderTargetExtras();
        syncBodyField();
        refresh(0);
      },
    });
    const targetField = h('div', { class: 'field bot-target-row' },
      h('span', { class: 'bot-field-label' }, '动作目标', helpDot('输入关键词可即时筛选：能力（统一能力目录，按需填参数）、内置页面、指定榜单、快捷动作、内置特殊页或自定义子菜单。')),
      targetSelect.el);
    const targetExtras = h('div', { class: 'bot-target-extras' });

    // ---- 3. 页面正文：Token 模板（可编辑文案 + 不可编辑变量） ----
    const bodyKinds = ['submenu', 'builtin', 'hot_keywords', 'category_list', 'ranking_index', 'ranking_board', 'page'];
    const bodyTplKey = templateKeyForNode(sel);
    const defaultBodyTpl = (BOT_SCHEMA.body_templates && BOT_SCHEMA.body_templates[bodyTplKey]) || '';
    const bodySourceHint = h('span', { class: 'bot-body-source' });
    const bodyResetBtn = h('button', { type: 'button', class: 'bot-link-btn', text: '恢复内置', hidden: true });
    let bodyEditor;
    const refreshBodySource = () => {
      const custom = !!(sel.body_text && sel.body_text.trim());
      bodySourceHint.textContent = custom ? '已自定义模板' : '当前使用内置模板';
      bodyResetBtn.hidden = !custom;
    };
    bodyEditor = makeTokenEditor({
      value: botMenuLocalizeTokens(sel.body_text && sel.body_text.trim() ? sel.body_text : defaultBodyTpl),
      ariaLabel: '页面正文',
      placeholder: '编辑正文文案或插入变量…',
      onInput: (value) => {
        bodyDirty = true;
        sel.body_text = value;
        refreshBodySource();
        scheduleSave(sel.id, 500);
      },
      onBlur: () => {
        if (!sel.body_text || !sel.body_text.trim()) {
          bodyEditor.setValue(botMenuLocalizeTokens(defaultBodyTpl));
          refreshBodySource();
        }
      },
    });
    bodyResetBtn.addEventListener('click', () => {
      bodyDirty = false;
      sel.body_text = '';
      bodyEditor.setValue(botMenuLocalizeTokens(defaultBodyTpl));
      refreshBodySource();
      scheduleSave(sel.id, 0);
    });
    if (bodyTplKey && botDynamicVarsFor(bodyTplKey).length) {
      api(`/api/admin/menu-preview${previewParams({ node_id: Number(sel.id) })}`).then((p) => {
        if (!p || !Array.isArray(p.body_vars)) return;
        if (Number(botMenuDesigner.selected) !== Number(sel.id)) return;
        const vals = {};
        for (const v of p.body_vars) vals[v.key] = v.value || '';
        bodyEditor.setVarValues(vals);
      }).catch(() => {});
    }
    const bodyField = h('div', { class: 'bot-inspector-section is-grow' },
      h('div', { class: 'bot-body-head' },
        sectionTitle('页面正文', '正文由可编辑文案 + 不可编辑变量 token 组成：配置变量来自系统设置，动态变量由页面实时数据填充；直接编辑文字或插入变量；清空恢复内置模板。'),
        bodySourceHint, bodyResetBtn),
      bodyEditor.wrap,
      makeVarBar(bodyEditor, bodyTplKey));
    const syncBodyField = () => {
      const show = bodyKinds.includes(sel.kind);
      bodyField.hidden = !show;
      if (!show) return;
      bodyEditor.setPlaceholder(sel.kind === 'submenu'
        ? '自定义菜单正文（支持 HTML 与变量）'
        : '编辑页面文案或插入变量；清空恢复内置模板');
      refreshBodySource();
    };
    const renderTargetExtras = () => {
      targetExtras.replaceChildren();
      targetSelect.close();
      const isUrl = modeSel.value === 'url';
      targetField.hidden = isUrl;
      if (isUrl) {
        const kindSel = h('select', { 'aria-label': '链接类型' }, [
          h('option', { value: 'url', selected: sel.kind !== 'webapp', text: '🔗 外链' }),
          h('option', { value: 'webapp', selected: sel.kind === 'webapp', text: '📱 MiniApp' }),
        ]);
        const urlInput = h('input', { type: 'text', value: (sel.payload && sel.payload.url) || '', placeholder: 'https://...', 'aria-label': '目标链接' });
        kindSel.addEventListener('change', () => {
          sel.kind = kindSel.value;
          sel.payload = { ...(sel.payload || {}), url: urlInput.value.trim() };
          refresh(0);
        });
        const syncUrl = (delay) => {
          sel.kind = kindSel.value;
          sel.payload = { ...(sel.payload || {}), url: urlInput.value.trim() };
          refresh(delay);
        };
        urlInput.addEventListener('input', () => syncUrl(450));
        urlInput.addEventListener('change', () => syncUrl(0));
        targetExtras.append(h('div', { class: 'bot-inspector-grid bot-compact-grid' },
          h('label', { class: 'field' }, h('span', { class: 'bot-field-label' }, '链接类型'), kindSel),
          h('label', { class: 'field' }, h('span', { class: 'bot-field-label' }, '目标链接', helpDot('必须以 https:// 开头；点击按钮由 Telegram 直接打开。WebApp 为站内 MiniApp 打开方式。')), urlInput)));
        return;
      }
      const value = targetSelect.getValue();
      const idx = value.indexOf(':');
      const kind = idx < 0 ? value : value.slice(0, idx);
      const key = idx < 0 ? '' : value.slice(idx + 1);
      if (kind === 'capability') {
        const cap = botMenuCapability(key);
        const argSpec = cap && cap.args;
        if (argSpec && argSpec.kind === 'select') {
          const argSel = h('select', { 'aria-label': '能力参数' });
          argSel.append(h('option', { value: '', selected: !(sel.payload && sel.payload.args), text: '默认' }));
          for (const opt of (argSpec.options || [])) {
            argSel.append(h('option', { value: opt.value, selected: (sel.payload && sel.payload.args) === opt.value, text: `${opt.label} · ${opt.value}` }));
          }
          argSel.addEventListener('change', () => {
            sel.payload = { ...(sel.payload || {}), capability: key, args: argSel.value };
            refresh(0);
            renderTargetExtras();
          });
          targetExtras.append(h('label', { class: 'field' }, h('span', { class: 'bot-field-label' }, '能力参数'), argSel));
        } else if (argSpec && argSpec.kind === 'text') {
          const argInput = h('input', { type: 'text', value: (sel.payload && sel.payload.args) || '', placeholder: argSpec.placeholder || '', 'aria-label': '能力参数' });
          argInput.addEventListener('input', () => {
            sel.payload = { ...(sel.payload || {}), capability: key, args: argInput.value.trim() };
            refresh(450);
          });
          argInput.addEventListener('change', () => {
            sel.payload = { ...(sel.payload || {}), capability: key, args: argInput.value.trim() };
            refresh(0);
          });
          targetExtras.append(h('label', { class: 'field' }, h('span', { class: 'bot-field-label' }, '能力参数'), argInput));
        }
      } else if (kind === 'builtin') {
        const spec = botMenuPageSpec(key);
        if (spec && spec.admin_route) {
          targetExtras.append(h('div', { class: 'bot-target-links' },
            h('a', { class: 'bot-link-btn', href: spec.admin_route, text: '前往配置 →' })));
        }
      }
    };

    modeSel.addEventListener('change', () => {
      const mode = modeSel.value;
      if (mode === 'url') {
        sel.kind = 'url';
        sel.payload = { url: (sel.payload && sel.payload.url) || '' };
      } else if (sel.kind === 'url' || sel.kind === 'webapp') {
        sel.kind = 'submenu';
        sel.payload = mode === 'new_message' ? { mode: 'new_message' } : {};
        targetSelect.setValue('submenu');
      } else {
        const p = { ...(sel.payload || {}) };
        if (mode === 'new_message') p.mode = 'new_message'; else delete p.mode;
        sel.payload = p;
      }
      renderTargetExtras();
      syncBodyField();
      refresh(0);
    });
    inspectorMount.replaceChildren(h('div', { class: 'bot-inspector-card' },
      h('div', { class: 'bot-inspector-head' },
        h('div', { class: 'bot-inspector-title-wrap' }, kickerEl, headerTitle, h('p', { class: 'bot-inspector-path', text: pathText })),
        statusEl),
      h('div', { class: 'bot-inspector-scroll' },
        h('div', { class: 'bot-inspector-section bot-click-section' },
          h('div', { class: 'bot-title-mode-row' },
            h('label', { class: 'field' },
              h('span', { class: 'bot-field-label' }, '按钮标题', helpDot('图标就是 emoji，与文案在同一个输入框（例：🔹 新按钮）；自动拆分为图标 + 文案。')),
              titleInput),
            h('label', { class: 'field' },
              h('span', { class: 'bot-field-label' }, '触发方式', helpDot('内联变化：编辑当前消息；下条打开：发送新消息；打开链接：URL / MiniApp。')),
              modeSel)),
          targetField,
          targetExtras),
        bodyField)));

    renderTargetExtras();
    syncBodyField();
  };
  let ctxMenu = null;
  const closeCtxMenu = () => {
    if (ctxMenu) { ctxMenu.remove(); ctxMenu = null; }
    document.removeEventListener('click', closeCtxMenu, true);
    document.removeEventListener('keydown', ctxEsc, true);
  };
  const ctxEsc = (e) => { if (e.key === 'Escape') closeCtxMenu(); };
  const showContextMenu = (x, y, items) => {
    closeCtxMenu();
    ctxMenu = h('div', { class: 'phone-ctx-menu', role: 'menu' },
      items.map((it) => h('button', {
        type: 'button',
        role: 'menuitem',
        class: `phone-ctx-item${it.danger ? ' danger' : ''}`,
        text: it.label,
        onclick: (e) => { e.stopPropagation(); closeCtxMenu(); try { it.run(); } catch (err) { toast(errorMessage(err), 'error'); } },
      })));
    document.body.append(ctxMenu);
    const rect = ctxMenu.getBoundingClientRect();
    ctxMenu.style.left = `${Math.min(window.innerWidth - rect.width - 8, Math.max(8, x))}px`;
    ctxMenu.style.top = `${Math.min(window.innerHeight - rect.height - 8, Math.max(8, y))}px`;
    setTimeout(() => {
      document.addEventListener('click', closeCtxMenu, true);
      document.addEventListener('keydown', ctxEsc, true);
    }, 0);
  };

  const paintAll = () => {
    resolveView();
    paintCrumbs();
    paintPhone();
    paintInspector();
    loadPreview();
  };

  paintAll();

  const designer = h('div', { class: 'bot-designer' },
    h('section', { class: 'phone-stage' }, phoneMount),
    inspectorMount);

  const stack = h('div', { class: 'stack' }, designer);
  return { body: stack, actions: [] };
}
