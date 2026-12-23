import { h } from '../../core.js';
import {
  editorState, ensureDoc, ensurePage, nodeByKey, nodeAction, hasChildren, nodeDepth,
  childrenOf, allChoices, findActionSpec, genActionRefFromChoice, assignAction, clearNodeAction,
  internalPageKey, allowedVariables, scopeTheme, moduleTheme,
} from './state.js';

function section(title, ...children) {
  return h('section', { class: 'menu-inspector-section' }, h('h4', { text: title }), ...children);
}
function field(label, control, help = '') {
  return h('label', { class: 'menu-field' },
    h('span', { class: 'menu-field-label', text: label }),
    control,
    help ? h('span', { class: 'menu-field-help', text: help }) : null);
}
function input(value, onInput, attrs = {}) {
  return h('input', { class: 'input', type: 'text', value: value ?? '', ...attrs, oninput: (e) => onInput(e.target.value) });
}
function textarea(value, onInput, attrs = {}) {
  return h('textarea', { class: 'input', rows: 3, ...attrs, oninput: (e) => onInput(e.target.value) }, value ?? '');
}
function checkbox(checked, onChange, label) {
  const box = h('input', { type: 'checkbox', checked: !!checked, onchange: (e) => onChange(e.target.checked) });
  return h('label', { class: 'menu-check' }, box, h('span', { text: label }));
}
function selectEl(options, value, onChange, attrs = {}) {
  const sel = h('select', { class: 'input', ...attrs, onchange: (e) => onChange(e.target.value) });
  for (const opt of options) {
    const o = h('option', { value: opt.value, disabled: !!opt.disabled, text: opt.label });
    if (String(opt.value) === String(value ?? '')) o.selected = true;
    sel.append(o);
  }
  return sel;
}

function themeTitle(theme) {
  if (!theme) return '全部功能';
  if (theme === 'system') return '系统导航与通用';
  const m = (editorState.schema.modules || []).find((x) => x.theme === theme || x.key === theme);
  return m?.title || theme;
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
  const list = h('div', { class: 'menu-block-list' });
  page.blocks.forEach((block, idx) => {
    const spec = (editorState.schema.blocks || []).find((b) => b.key === block.block_key);
    const dataObj = block.data && typeof block.data === 'object' ? block.data : {};
    const textVal = dataObj.text ?? dataObj.message ?? '';
    const titleVal = block.style?.title || '';
    const card = h('div', { class: 'menu-block-card' },
      h('div', { class: 'menu-block-head' },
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
  const pick = h('select', { class: 'input' }, ...available.map((b) => h('option', { value: b.key, text: `${b.title}${b.description ? ` · ${b.description}` : ''}` })));
  const addBtn = h('button', { type: 'button', class: 'btn btn-sm', text: '＋ 添加内容区块', onclick: () => {
    const key = pick.value;
    if (!key) return;
    page.blocks.push({ key: `b_${Date.now().toString(36)}`, block_key: key, data: {}, style: {}, rule: null, enabled: true });
    handlers.changed(); handlers.rerender();
  } });
  container.append(list, h('div', { class: 'menu-inline-add' }, pick, addBtn));
}

function renderNodeInspector(root, node, handlers) {
  const doc = ensureDoc();
  const pageKey = node.page_key || 'root';
  const container = hasChildren(node.node_key);
  const depth = nodeDepth(node.node_key);
  const action = nodeAction(node);
  const choices = allChoices(pageKey);

  root.append(h('div', { class: 'menu-inspector-head' },
    h('div', {},
      h('b', { text: '按钮设置' }),
      h('span', { text: `${node.icon || ''} ${node.label || '未命名按钮'}`.trim() })),
    h('button', { type: 'button', class: 'btn btn-sm', text: '取消选中', onclick: () => handlers.onSelectNode?.(null) })));

  root.append(section('按钮',
    field('图标', input(node.icon, (v) => { node.icon = v; handlers.changed(); handlers.rerenderSoon(); }, { placeholder: '例如 🧭' })),
    field('名称', input(node.label, (v) => { node.label = v; handlers.changed(); handlers.rerenderSoon(); }, { placeholder: '例如 发现' })),
    checkbox(node.enabled !== false, (v) => { node.enabled = v; handlers.changed(); }, '启用这个按钮'),
    container ? null : field('点击后消息', selectEl([
      { value: 'inline', label: '在当前消息里切换' },
      { value: 'new_message', label: '发一条新消息' },
    ], node.trigger || 'inline', (v) => { node.trigger = v; handlers.changed(); }))));

  const actionSection = section('点了之后');
  if (container) {
    actionSection.append(
      h('div', { class: 'menu-notice', text: '这个按钮已经有内部页，点击会进入下级菜单。' }),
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
    const sel = h('select', { class: 'input', onchange: (e) => {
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
        actionSection.append(h('div', { class: 'menu-summary-line', text: `已选择：${spec?.title || action.target}` }));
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
          actionSection.append(h('div', { class: 'menu-notice', text: '当前页面没有可用的动态变量，请改选其他功能。' }));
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
        actionSection.append(h('div', { class: 'menu-summary-line', text: action.verb === 'nav_back' ? '点击后返回上一页。' : '点击后回到这个 BOT 的首页。' }));
      }
    }
  }
  root.append(actionSection);

  const more = h('details', { class: 'menu-more' }, h('summary', { text: '更多设置' }));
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
    })),
    ruleMode === 'rollout' ? field('开放比例（%）', rolloutInput) : null);
  more.append(ruleGroup);
  root.append(more);

  const footer = h('div', { class: 'menu-inspector-actions' });
  if (container) footer.append(h('button', { type: 'button', class: 'btn btn-sm', text: '进入内部页', onclick: () => handlers.onEnterNode?.(node.node_key) }));
  if (depth < 3) footer.append(h('button', { type: 'button', class: 'btn btn-sm', text: container ? '加子按钮' : '变成下级菜单', onclick: () => handlers.onAddChild?.(node.node_key) }));
  footer.append(h('button', { type: 'button', class: 'btn btn-sm btn-danger', text: '删除按钮', onclick: () => handlers.onDelete?.(node.node_key) }));
  root.append(footer);
}

function renderPageInspector(root, handlers) {
  const doc = ensureDoc();
  const pk = editorState.pageKey || 'root';
  const page = ensurePage(doc, pk);
  const ownerKey = pk.startsWith('p:') ? pk.slice(2) : null;
  const owner = ownerKey ? nodeByKey(ownerKey) : null;
  root.append(h('div', { class: 'menu-inspector-head' },
    h('div', {},
      h('b', { text: pk === 'root' ? '根菜单页面' : '内部页设置' }),
      h('span', { text: pk === 'root' ? '首页欢迎语与按钮' : (owner?.label || page.title || '内部页') }))));
  if (pk === 'root') {
    root.append(section('首页文字',
      field('欢迎语', textarea(page.body_template || doc.root_text || '', (v) => {
        page.body_template = v; doc.root_text = v; handlers.changed();
      }, { rows: 4, placeholder: '可留空使用默认欢迎语；支持 {品牌} 等变量' }),
      '这里的文字会显示在首页按钮上方。')));
  } else {
    root.append(section('页面内容',
      field('页面标题', input(page.title || '', (v) => { page.title = v; handlers.changed(); })),
      field('页面正文', textarea(page.body_template || '', (v) => { page.body_template = v; handlers.changed(); }, { rows: 3, placeholder: '可留空使用默认文字；支持 Telegram 富文本' })),
      field('功能范围', h('div', { class: 'menu-readonly', text: themeTitle(scopeTheme(pk)) }),
        '这个内部页只能选择同一主题下的功能；返回/首页始终可选。')));
    renderPageBlocks(root, pk, handlers);
  }
  root.append(h('div', { class: 'menu-inspector-tip' },
    h('b', { text: '小提示' }),
    h('span', { text: '右键手机屏空白处可以新建按钮；点击已有按钮可选中并编辑。' })));
}

export function renderInspector(root, handlers) {
  root.replaceChildren();
  if (!editorState.doc) {
    root.append(h('div', { class: 'menu-empty', text: '还没有菜单画布，请先在中间选择新建。' }));
    return;
  }
  const node = editorState.selectedNodeKey ? nodeByKey(editorState.selectedNodeKey) : null;
  if (node) renderNodeInspector(root, node, handlers);
  else renderPageInspector(root, handlers);
}
