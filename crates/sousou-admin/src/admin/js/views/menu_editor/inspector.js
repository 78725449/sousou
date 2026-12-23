import { h } from '../../core.js';
import {
  editorState, ensureDoc, ensurePage, nodeByKey, nodeAction, hasChildren, nodeDepth,
  childrenOf, allChoices, findActionSpec, genActionRefFromChoice, assignAction, clearNodeAction,
  internalPageKey, allowedVariables, scopeTheme, moduleTheme, pathTrail,
} from './state.js';

function helpDot(text) {
  const dot = h('button', { type: 'button', class: 'bot-help-dot', text: '?', 'aria-label': '查看说明', title: '帮助' });
  let pop = null;
  const show = () => {
    if (!text) return;
    if (!pop) {
      pop = h('div', { class: 'bot-help-pop', text });
      document.body.append(pop);
      const r = dot.getBoundingClientRect();
      pop.style.left = Math.max(8, Math.min(window.innerWidth - 320, r.left)) + 'px';
      pop.style.top = (r.bottom + 6) + 'px';
    }
  };
  const hide = () => { if (pop) { pop.remove(); pop = null; } };
  dot.addEventListener('mouseenter', show);
  dot.addEventListener('mouseleave', hide);
  dot.addEventListener('focus', show);
  dot.addEventListener('blur', hide);
  return dot;
}
function section(title, ...args) {
  let help = '';
  let children = args;
  if (args.length && typeof args[0] === 'string') { help = args[0]; children = args.slice(1); }
  const body = h('div', { class: 'bot-body-head' });
  if (title) body.append(h('div', { class: 'bot-section-title' }, h('span', { text: title }), help ? helpDot(help) : null));
  return h('div', { class: 'bot-inspector-section' }, body, ...children);
}
function field(label, control, help = '') {
  return h('label', { class: 'field' },
    h('span', { class: 'bot-field-label' }, label, help ? helpDot(help) : null),
    control);
}
function input(value, onInput, attrs = {}) {
  return h('input', { type: 'text', value: value ?? '', ...attrs, oninput: (e) => onInput(e.target.value) });
}
function textarea(value, onInput, attrs = {}) {
  return h('textarea', { rows: 3, ...attrs, oninput: (e) => onInput(e.target.value) }, value ?? '');
}
function checkbox(checked, onChange, label) {
  const box = h('input', { type: 'checkbox', checked: !!checked, onchange: (e) => onChange(e.target.checked) });
  return h('label', { class: 'field' }, h('span', { class: 'bot-field-label' }, label), box);
}
function selectEl(options, value, onChange, attrs = {}) {
  const sel = h('select', { ...attrs, onchange: (e) => onChange(e.target.value) });
  for (const opt of options) {
    const o = h('option', { value: opt.value, disabled: !!opt.disabled, text: opt.label });
    if (String(opt.value) === String(value ?? '')) o.selected = true;
    sel.append(o);
  }
  return sel;
}
function splitTitle(raw) {
  const text = String(raw || '').trim();
  if (!text) return { icon: '', label: '' };
  const m = text.match(/^([\p{Extended_Pictographic}\p{Emoji_Presentation}\uFE0F\u200D]+)\s*(.*)$/u);
  if (m && m[2]) return { icon: m[1], label: m[2].trim() };
  return { icon: '', label: text };
}
function labelOfNode(node) {
  const icon = String(node.icon || '').trim();
  const label = String(node.label || '').trim();
  return icon && label ? icon + ' ' + label : (icon || label || '按钮');
}
function themeTitle(theme) {
  if (!theme) return '全部功能';
  if (theme === 'system') return '系统导航与通用';
  const m = (editorState.schema.modules || []).find((x) => x.theme === theme || x.key === theme);
  return m?.title || theme;
}

function saveBadge() {
  return h('span', { class: 'menu-autosave', 'data-save-status': '1', text: editorState.saving ? '保存中…' : '已自动保存' });
}

function ruleSummary(rule) {
  if (!rule || !Array.isArray(rule.all) || !rule.all.length) return 'all';
  const c = rule.all[0];
  if (c.fact === 'user.role' && c.op === 'eq' && c.value === 'admin') return 'admin';
  if (c.fact === 'rollout.percent' && c.op === 'lte') return `rollout:${Number(c.value) || 0}`;
  return 'all';
}

function applyRule(node, mode, percent = 10) {
  if (mode === 'all') node.rule = null;
  else if (mode === 'admin') node.rule = { all: [{ fact: 'user.role', op: 'eq', value: 'admin' }] };
  else node.rule = { all: [{ fact: 'rollout.percent', op: 'lte', value: Math.max(0, Math.min(100, Number(percent) || 0)) }] };
}

function actionChoiceValue(c) {
  return `${c.module_key || 'system'}|${c.verb}|${c.target || ''}`;
}

function renderPageBlocks(container, pageKey, handlers) {
  const doc = ensureDoc();
  const page = ensurePage(doc, pageKey);
  page.blocks = Array.isArray(page.blocks) ? page.blocks : [];
  const list = h('div', { class: 'bot-target-extras' });
  page.blocks.forEach((block, idx) => {
    const spec = (editorState.schema.blocks || []).find((b) => b.key === block.block_key);
    const dataObj = block.data && typeof block.data === 'object' ? block.data : {};
    const textVal = dataObj.text ?? dataObj.message ?? '';
    const titleVal = block.style?.title || '';
    const card = h('div', { class: 'bot-target-meta' },
      h('div', { class: 'bot-target-meta-head' },
        h('b', { text: spec?.title || '内容区块' }),
        h('button', { type: 'button', class: 'btn btn-sm btn-danger', text: '移除', onclick: () => { page.blocks.splice(idx, 1); handlers.changed(); handlers.rerender(); } })),
      field('文字内容', textarea(textVal, (v) => {
        block.data = { ...(block.data || {}), text: v };
        if ('message' in (block.data || {})) block.data.message = v;
        handlers.changed();
      }, { rows: 2 })),
      field('区块标题', input(titleVal, (v) => {
        block.style = { ...(block.style || {}), title: v };
        handlers.changed();
      })));
    list.append(card);
  });
  const available = (editorState.schema.blocks || []).filter((b) => {
    const scope = scopeTheme(pageKey);
    if (!scope || b.module_key === 'shared' || b.module_key === scope || b.module_key === 'system') return true;
    return false;
  });
  const pick = h('select', {}, ...available.map((b) => h('option', { value: b.key, text: `${b.title}${b.description ? ` · ${b.description}` : ''}` })));
  const addBtn = h('button', { type: 'button', class: 'btn btn-sm', text: '＋ 添加内容区块', onclick: () => {
    const key = pick.value;
    if (!key) return;
    page.blocks.push({ key: `b_${Date.now().toString(36)}`, block_key: key, data: {}, style: {}, rule: null, enabled: true });
    handlers.changed(); handlers.rerender();
  } });
  container.append(list, h('div', { class: 'bot-target-links' }, pick, addBtn));
}

function renderNodeInspector(root, node, handlers) {
  const doc = ensureDoc();
  const pageKey = node.page_key || 'root';
  const container = hasChildren(node.node_key);
  const depth = nodeDepth(node.node_key);
  const action = nodeAction(node);
  const choices = allChoices(pageKey);

  const card = h('div', { class: 'bot-inspector-card' });
  const headEl = h('div', { class: 'bot-inspector-head' });
  const scroll = h('div', { class: 'bot-inspector-scroll' });
  const trail = pathTrail(pageKey).map((n) => labelOfNode(n));
  const pathText = ['/start', ...trail, labelOfNode(node)].join(' › ');
  headEl.append(
    h('div', { class: 'bot-inspector-title-wrap' },
      h('div', { class: 'bot-inspector-kicker', text: '按钮设置' }),
      h('h3', { text: labelOfNode(node) || '（未命名按钮）' }),
      h('p', { class: 'bot-inspector-path', text: pathText })),
    h('div', { class: 'bot-inspector-status' }, saveBadge()));
  card.append(headEl, scroll);
  root.append(card);

  const titleInput = input(labelOfNode(node), (v) => {
    const parsed = splitTitle(v);
    node.icon = parsed.icon;
    node.label = parsed.label;
    handlers.changed();
    handlers.rerenderSoon();
  }, { placeholder: '🔹 按钮文案', maxlength: 48, 'aria-label': '按钮标题' });
  const modeSel = selectEl([
    { value: 'inline', label: '内联变化' },
    { value: 'new_message', label: '下条打开' },
  ], node.trigger || 'inline', (v) => { node.trigger = v; handlers.changed(); });
  scroll.append(h('div', { class: 'bot-inspector-section bot-click-section' },
    h('div', { class: 'bot-title-mode-row' },
      field('按钮标题', titleInput, '图标就是 emoji，与文案在同一个输入框（例：🔹 新按钮）；自动拆分为图标 + 文案。'),
      container ? null : field('触发方式', modeSel, '内联变化：编辑当前消息；下条打开：发送新消息。')),
    checkbox(node.enabled !== false, (v) => { node.enabled = v; handlers.changed(); }, '启用这个按钮')));

  const actionSection = section('点了之后');
  if (container) {
    actionSection.append(
      h('div', { class: 'bot-target-meta', text: '这个按钮已经有内部页，点击会进入下级菜单。' }),
      h('button', { type: 'button', class: 'btn btn-sm', text: '进入内部页', onclick: () => handlers.onEnterNode?.(node.node_key) }),
      h('div', { class: 'menu-field-help', text: '如果希望它直接执行功能，请先删除内部页里的全部按钮。' }));
  } else {
    const currentVal = action ? actionChoiceValue(action) : '__none';
    const opts = [{ value: '__none', label: '请选择点了之后做什么…' }];
    const grouped = new Map();
    for (const c of choices) {
      const theme = c.theme || 'system';
      if (!grouped.has(theme)) grouped.set(theme, []);
      grouped.get(theme).push(c);
    }
    const ordered = [...grouped.keys()].sort((a, b) => (a === 'system' ? 1 : b === 'system' ? -1 : 0));
    for (const theme of ordered) {
      const optGroup = h('optgroup', { label: themeTitle(theme) });
      for (const c of grouped.get(theme)) {
        const o = h('option', { value: actionChoiceValue(c), disabled: c.status === 'planned', text: `${c.title}${c.status === 'planned' ? '（暂未开放）' : ''}` });
        if (actionChoiceValue(c) === currentVal) o.selected = true;
        optGroup.append(o);
      }
      opts.push({ group: optGroup });
    }
    const sel = h('select', { onchange: (e) => {
      const v = e.target.value;
      if (v === '__none') { clearNodeAction(node); handlers.changed(); handlers.rerender(); return; }
      const c = choices.find((x) => actionChoiceValue(x) === v);
      if (!c) return;
      const existingKey = action?.key || null;
      const ref = genActionRefFromChoice(c, existingKey);
      assignAction(node, ref);
      handlers.changed(); handlers.rerender();
    } });
    sel.append(h('option', { value: '__none', text: opts[0].label }));
    for (const opt of opts.slice(1)) sel.append(opt.group);
    actionSection.append(field('具体做什么', sel));

    if (action) {
      if (action.verb === 'open_page' || action.verb === 'run') {
        const spec = findActionSpec(action.module_key, action.verb, action.target);
        actionSection.append(h('div', { class: 'bot-inspector-path', text: `已选择：${spec?.title || action.target}` }));
        if (action.verb === 'run') {
          const args = action.params?.args ?? '';
          actionSection.append(field('附加参数', input(args, (v) => {
            action.params = { ...(action.params || {}), args: v };
            handlers.changed();
          }), '一般留空即可；需要时按功能说明填写。'));
        }
      } else if (action.verb === 'search') {
        actionSection.append(field('搜索关键词', input(action.params?.q || '', (v) => {
          action.params = { ...(action.params || {}), q: v };
          handlers.changed();
        }, { placeholder: '用户点击后按这个关键词搜索' })));
      } else if (action.verb === 'open_url' || action.verb === 'open_webapp') {
        actionSection.append(field('链接地址', input(action.target, (v) => { action.target = v; handlers.changed(); }, { placeholder: 'https://...' })));
      } else if (action.verb === 'copy_text' || action.verb === 'text') {
        actionSection.append(field(action.verb === 'copy_text' ? '纯文本内容' : '显示文字', textarea(action.target, (v) => { action.target = v; handlers.changed(); })));
      } else if (action.verb === 'dynamic_var') {
        const vars = allowedVariables(pageKey);
        if (!vars.length) {
          actionSection.append(h('div', { class: 'bot-target-meta', text: '当前页面没有可用的动态变量，请改选其他功能。' }));
        } else {
          actionSection.append(field('选择动态变量', selectEl(
            [{ value: '', label: '请选择…' }, ...vars.map((v) => ({ value: v, label: v }))],
            action.target || '',
            (v) => { action.target = v; handlers.changed(); })));
        }
      } else if (action.verb === 'prompt_input') {
        actionSection.append(field('输入类型', selectEl([
          { value: 'text', label: '文字' }, { value: 'number', label: '数字' },
        ], action.target || 'text', (v) => { action.target = v; handlers.changed(); })));
      } else if (action.verb === 'nav_back' || action.verb === 'nav_home') {
        actionSection.append(h('div', { class: 'bot-inspector-path', text: action.verb === 'nav_back' ? '点击后返回上一页。' : '点击后回到这个 BOT 的首页。' }));
      }
    }
  }
  scroll.append(actionSection);

  const more = section('更多设置');
  if (container) {
    const content = h('div', { class: 'menu-more-group' }, h('h5', { text: '页面内容' }));
    const pk = internalPageKey(node.node_key);
    const page = ensurePage(doc, pk, node.label || '内部页');
    content.append(field('页面标题', input(page.title || '', (v) => { page.title = v; handlers.changed(); })));
    content.append(field('页面正文', textarea(page.body_template || '', (v) => { page.body_template = v; handlers.changed(); }, { placeholder: '可留空使用默认文字；支持 Telegram 富文本' })));
    renderPageBlocks(content, pk, handlers);
    more.append(content);
  }
  const appearance = h('div', { class: 'menu-more-group' }, h('h5', { text: '外观' }),
    field('按钮样式', selectEl([
      { value: 'default', label: '普通' }, { value: 'primary', label: '主要（每页最多一个）' },
      { value: 'success', label: '推荐' }, { value: 'danger', label: '警示' },
    ], node.style?.button_style || 'default', (v) => { node.style = { ...(node.style || {}), button_style: v }; handlers.changed(); })));
  more.append(appearance);

  const currentRule = ruleSummary(node.rule);
  const ruleMode = currentRule.startsWith('rollout:') ? 'rollout' : currentRule;
  const ruleGroup = h('div', { class: 'menu-more-group' }, h('h5', { text: '谁可以看到' }));
  const rolloutInput = input(String(currentRule.startsWith('rollout:') ? currentRule.split(':')[1] : '10'), (v) => {
    if (ruleMode === 'rollout') { applyRule(node, 'rollout', v); handlers.changed(); }
  }, { type: 'number', min: 0, max: 100 });
  ruleGroup.append(
    field('可见范围', selectEl([
      { value: 'all', label: '所有人' }, { value: 'admin', label: '仅管理员' }, { value: 'rollout', label: '按比例逐步开放' },
    ], ruleMode, (v) => {
      applyRule(node, v, rolloutInput.value);
      handlers.changed(); handlers.rerender();
    })));
  if (ruleMode === 'rollout') ruleGroup.append(field('开放比例（%）', rolloutInput));
  more.append(ruleGroup);
  scroll.append(more);

  const footer = h('div', { class: 'bot-inspector-actions' });
  if (container) footer.append(h('button', { type: 'button', class: 'btn btn-sm', text: '进入内部页', onclick: () => handlers.onEnterNode?.(node.node_key) }));
  if (depth < 3) footer.append(h('button', { type: 'button', class: 'btn btn-sm', text: container ? '加子按钮' : '变成下级菜单', onclick: () => handlers.onAddChild?.(node.node_key) }));
  footer.append(h('button', { type: 'button', class: 'btn btn-sm btn-danger', text: '删除按钮', onclick: () => handlers.onDelete?.(node.node_key) }));
  card.append(footer);
}

const BOT_VARS = [
  { label: '品牌', token: '{品牌}', cls: 'var-brand' },
  { label: '英文', token: '{英文}', cls: 'var-latin' },
  { label: '频道', token: '{频道}', cls: 'var-channel' },
  { label: '备用', token: '{备用}', cls: 'var-backup' },
];

function insertToken(ta, token, after) {
  const v = String(ta.value || '');
  const start = ta.selectionStart == null ? v.length : ta.selectionStart;
  const end = ta.selectionEnd == null ? v.length : ta.selectionEnd;
  ta.value = v.slice(0, start) + token + v.slice(end);
  ta.focus();
  ta.selectionStart = ta.selectionEnd = start + token.length;
  if (after) after();
}

function renderPageInspector(root, handlers) {
  const doc = ensureDoc();
  const pk = editorState.pageKey || 'root';
  const page = ensurePage(doc, pk);
  const ownerKey = pk.startsWith('p:') ? pk.slice(2) : null;
  const owner = ownerKey ? nodeByKey(ownerKey) : null;
  const card = h('div', { class: 'bot-inspector-card' });
  const headEl = h('div', { class: 'bot-inspector-head' });
  const scroll = h('div', { class: 'bot-inspector-scroll' });
  const trail = pathTrail(pk).map((n) => labelOfNode(n));
  const rootText = String(page.body_template || doc.root_text || '').trim();
  const title = pk === 'root' ? (rootText ? '根菜单（自定义欢迎语）' : '根菜单') : (owner ? labelOfNode(owner) : (page.title || '内部页'));
  const pathText = ['/start', ...trail].join(' › ');
  headEl.append(
    h('div', { class: 'bot-inspector-title-wrap' },
      h('div', { class: 'bot-inspector-kicker', text: '页面设置' }),
      h('h3', { text: title }),
      pk === 'root' ? null : h('p', { class: 'bot-inspector-path', text: pathText })),
    h('div', { class: 'bot-inspector-status' }, saveBadge()));
  card.append(headEl, scroll);
  root.append(card);

  if (pk === 'root') {
    const ta = h('textarea', {
      class: 'bot-body-input is-plain', rows: 6,
      placeholder: '可留空使用默认欢迎语；支持 {品牌} 等变量',
      oninput: (e) => { page.body_template = e.target.value; doc.root_text = e.target.value; handlers.changed(); },
    }, page.body_template || doc.root_text || '');
    const editor = h('div', { class: 'bot-body-editor' }, ta);
    const chips = h('div', { class: 'bot-var-chips' },
      ...BOT_VARS.map((v) => h('button', {
        type: 'button', class: 'bot-var-chip ' + v.cls, text: '{' + v.label + '}',
        onclick: () => insertToken(ta, v.token, () => { page.body_template = ta.value; doc.root_text = ta.value; handlers.changed(); }),
      })));
    scroll.append(h('div', { class: 'bot-inspector-section is-grow' },
      h('div', { class: 'bot-body-head' },
        h('div', { class: 'bot-section-title' }, h('span', { text: '第一条消息 · 根欢迎语' }), helpDot('触发 /start 时发送的第一条消息；支持 Telegram HTML；文字可自由编辑，品牌变量以彩色 token 嵌入。'))),
      editor, chips));
  } else {
    const titleInput = input(page.title || '', (v) => { page.title = v; handlers.changed(); });
    const ta = h('textarea', {
      class: 'bot-body-input is-plain', rows: 6,
      placeholder: '可留空使用默认文字；支持 Telegram 富文本',
      oninput: (e) => { page.body_template = e.target.value; handlers.changed(); },
    }, page.body_template || '');
    const sectionEl = section('页面内容');
    sectionEl.append(
      field('页面标题', titleInput),
      field('页面正文', h('div', { class: 'bot-body-editor' }, ta)),
      field('功能范围', h('div', { class: 'bot-target-meta', text: themeTitle(scopeTheme(pk)) }), '这个内部页只能选择同一主题下的功能；返回/首页始终可选。'));
    scroll.append(sectionEl);
    renderPageBlocks(scroll, pk, handlers);
  }
  scroll.append(h('div', { class: 'bot-inspector-section' },
    h('div', { class: 'bot-section-title' }, h('span', { text: '小提示' })),
    h('div', { class: 'bot-inspector-path', text: '右键手机屏空白处可以新建按钮；点击已有按钮可选中并编辑。' })));
}

export function renderInspector(root, handlers) {
  root.replaceChildren();
  if (!editorState.doc) {
    root.append(h('div', { class: 'bot-inspector-card empty-inspector' },
      h('div', { class: 'empty-inspector-title', text: '菜单编排' }),
      h('div', { class: 'bot-inspector-path', text: '还没有菜单画布，请先在中间选择新建。' })));
    return;
  }
  const node = editorState.selectedNodeKey ? nodeByKey(editorState.selectedNodeKey) : null;
  if (node) renderNodeInspector(root, node, handlers);
  else renderPageInspector(root, handlers);
}
