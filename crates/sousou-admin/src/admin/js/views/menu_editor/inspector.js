import { h } from '../../core.js';
import {
  editorState, ensureDoc, ensurePage, nodeByKey, nodeAction, hasChildren, nodeDepth,
  allChoices, findActionSpec, genActionRefFromChoice, assignAction, clearNodeAction,
  internalPageKey, allowedVariables, scopeTheme, pathTrail,
} from './state.js';

const VERB_LABELS = {
  open_page: '打开页面',
  run: '执行功能',
  search: '搜索关键词',
  open_url: '打开链接',
  open_webapp: '打开小程序',
  copy_text: '复制文本',
  text: '显示文字',
  dynamic_var: '动态变量',
  prompt_input: '先输入再执行',
  nav_back: '返回上一页',
  nav_home: '返回首页',
};

function helpDot(text) {
  const dot = h('button', { type: 'button', class: 'bot-help-dot', text: '?', 'aria-label': '查看说明' });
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
  return h('label', { class: 'bot-inspector-check' }, box, h('span', { text: label }));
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
  return icon && label ? icon + ' ' + label : (icon || label || '未命名按钮');
}

function themeTitle(theme) {
  if (!theme) return '全部功能';
  if (theme === 'system') return '系统导航与通用';
  const m = (editorState.schema.modules || []).find((x) => x.theme === theme || x.key === theme);
  return m?.title || theme;
}

function moduleTitle(moduleKey) {
  if (!moduleKey || moduleKey === 'system') return '系统导航与通用';
  const m = (editorState.schema.modules || []).find((x) => x.key === moduleKey);
  return m?.title || moduleKey;
}

function normalizedParams(obj) {
  const raw = obj && typeof obj.params === 'object' && obj.params
    ? obj.params
    : (obj && typeof obj.default_params === 'object' && obj.default_params ? obj.default_params : {});
  const out = {};
  for (const key of Object.keys(raw).sort()) {
    const v = raw[key];
    if (v !== undefined && v !== null && v !== '') out[key] = v;
  }
  return JSON.stringify(out);
}

function actionChoiceValue(c) {
  return `${c.module_key || 'system'}|${c.verb || ''}|${c.target || ''}|${normalizedParams(c)}`;
}

function createSearchableSelect({ options, value, onChange, ariaLabel = '选择', placeholder = '搜索或选择…' }) {
  let opts = (options || []).slice();
  let cur = value;
  const valueEl = h('span', { class: 'bot-ss-value' });
  const caret = h('span', { class: 'bot-ss-caret', text: '▾' });
  const btn = h('button', {
    type: 'button', class: 'bot-ss-trigger', 'aria-label': ariaLabel,
    'aria-haspopup': 'listbox', 'aria-expanded': 'false',
  }, valueEl, caret);
  const search = h('input', {
    type: 'text', class: 'bot-ss-search', placeholder: '搜索功能…',
    'aria-label': `${ariaLabel}搜索`, autocomplete: 'off',
  });
  const list = h('div', { class: 'bot-ss-list', role: 'listbox', 'aria-label': ariaLabel });
  const pop = h('div', { class: 'bot-ss-pop', hidden: true }, search, list);
  const el = h('div', { class: 'bot-ss' }, btn, pop);

  const syncLabel = () => {
    const hit = opts.find((o) => o.value === cur);
    valueEl.replaceChildren();
    if (!hit) {
      valueEl.append(h('span', { class: 'bot-ss-label is-placeholder', text: placeholder }));
      btn.title = placeholder;
      return;
    }
    valueEl.append(h('span', { class: 'bot-ss-label', text: hit.label }));
    if (hit.desc) valueEl.append(h('span', { class: 'bot-ss-desc', text: hit.desc }));
    btn.title = [hit.group, hit.label, hit.desc].filter(Boolean).join(' · ');
  };

  const renderList = () => {
    const q = search.value.trim().toLowerCase();
    const shown = opts.filter((o) => !q || `${o.label || ''} ${o.desc || ''} ${o.group || ''}`.toLowerCase().includes(q));
    list.replaceChildren();
    if (!shown.length) {
      list.append(h('div', { class: 'bot-ss-empty', text: '没有匹配项' }));
      return;
    }
    let lastGroup = null;
    for (const o of shown) {
      if (o.group !== lastGroup) {
        lastGroup = o.group;
        list.append(h('div', { class: 'bot-ss-group', text: o.group || '' }));
      }
      list.append(h('button', {
        type: 'button', class: `bot-ss-option${o.value === cur ? ' is-selected' : ''}${o.disabled ? ' is-disabled' : ''}`,
        role: 'option', disabled: !!o.disabled, dataset: { value: o.value },
        title: o.desc ? `${o.label} · ${o.desc}` : o.label,
        text: o.label,
        onclick: () => {
          if (o.disabled) return;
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
  search.addEventListener('input', renderList);
  search.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { e.preventDefault(); close(); btn.focus(); }
    else if (e.key === 'Enter') {
      e.preventDefault();
      const first = list.querySelector('.bot-ss-option:not(:disabled)');
      if (first) first.click();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      const first = list.querySelector('.bot-ss-option:not(:disabled)');
      if (first) first.focus();
    }
  });
  list.addEventListener('keydown', (e) => {
    const items = Array.from(list.querySelectorAll('.bot-ss-option:not(:disabled)'));
    const idx = items.indexOf(document.activeElement);
    if (e.key === 'ArrowDown') { e.preventDefault(); if (items[idx + 1]) items[idx + 1].focus(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); if (idx > 0) items[idx - 1].focus(); else search.focus(); }
    else if (e.key === 'Escape') { e.preventDefault(); close(); btn.focus(); }
  });
  syncLabel();
  return { el, close, getValue: () => cur };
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
        h('button', { type: 'button', class: 'btn btn-sm btn-danger', text: '移除', onclick: () => {
          page.blocks.splice(idx, 1);
          handlers.changed();
          handlers.rerender();
        } })),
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
    return !scope || b.module_key === 'shared' || b.module_key === scope || b.module_key === 'system';
  });
  const pick = h('select', {}, ...available.map((b) => h('option', { value: b.key, text: `${b.title}${b.description ? ` · ${b.description}` : ''}` })));
  const addBtn = h('button', { type: 'button', class: 'btn btn-sm', text: '＋ 添加内容区块', onclick: () => {
    const key = pick.value;
    if (!key) return;
    page.blocks.push({ key: `b_${Date.now().toString(36)}`, block_key: key, data: {}, style: {}, rule: null, enabled: true });
    handlers.changed();
    handlers.rerender();
  } });
  container.append(list, h('div', { class: 'bot-target-links' }, pick, addBtn));
}

function buildTargetOptions(choices) {
  const options = [
    { value: '__none__', group: '按钮行为', label: '未选择功能', desc: '只保留按钮外观，稍后再配置' },
    { value: '__container__', group: '按钮行为', label: '进入下级菜单', desc: '点击进入这个按钮的内部页' },
  ];
  const grouped = new Map();
  const seen = new Set();
  for (const c of choices) {
    const value = actionChoiceValue(c);
    if (seen.has(value)) continue;
    seen.add(value);
    const group = themeTitle(c.theme || 'system');
    if (!grouped.has(group)) grouped.set(group, []);
    grouped.get(group).push(c);
  }
  for (const [group, items] of grouped) {
    for (const c of items) {
      const descParts = [VERB_LABELS[c.verb] || c.verb];
      const mod = moduleTitle(c.module_key);
      if (mod) descParts.push(mod);
      if (c.status === 'planned') descParts.unshift('暂未开放');
      else if (c.description) descParts.push(c.description);
      options.push({
        value: actionChoiceValue(c), group,
        label: `${c.title || c.target || '未命名功能'}${c.status === 'planned' ? '（暂未开放）' : ''}`,
        desc: descParts.filter(Boolean).join(' · '),
        disabled: c.status === 'planned',
        choice: c,
      });
    }
  }
  return options;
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
  const nodePathText = () => {
    const pathParts = ['/start', ...pathTrail(pageKey).map((n) => labelOfNode(n))];
    if (!container || pageKey !== internalPageKey(node.node_key)) pathParts.push(labelOfNode(node));
    return pathParts.join(' › ');
  };
  const headerTitle = h('h3', { text: labelOfNode(node) || '未命名按钮' });
  const headerPath = h('p', { class: 'bot-inspector-path', text: nodePathText() });
  headEl.append(
    h('div', { class: 'bot-inspector-title-wrap' },
      h('div', { class: 'bot-inspector-kicker', text: '按钮设置' }),
      headerTitle,
      headerPath));
  card.append(headEl, scroll);
  root.append(card);

  const titleValue = node.icon || node.label ? labelOfNode(node) : '';
  const titleInput = input(titleValue, (v) => {
    const parsed = splitTitle(v);
    node.icon = parsed.icon;
    node.label = parsed.label;
    headerTitle.textContent = labelOfNode(node) || '未命名按钮';
    headerPath.textContent = nodePathText();
    handlers.changed();
    handlers.rerenderSoon();
  }, { placeholder: '例如：🔥 热搜', maxlength: 48, 'aria-label': '按钮标题' });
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
      h('div', { class: 'menu-field-help', text: '如果希望它直接执行功能，请先删除内部页里的全部按钮。' }));
  } else {
    let options = buildTargetOptions(choices);
    let currentVal = '__none__';
    if (action) {
      const key = actionChoiceValue(action);
      if (options.some((o) => o.value === key)) {
        currentVal = key;
      } else {
        const loose = choices.find((c) => c.module_key === action.module_key && c.verb === action.verb && (c.target || '') === (action.target || ''));
        const spec = findActionSpec(action.module_key, action.verb, action.target);
        currentVal = '__custom__';
        options.splice(2, 0, {
          value: '__custom__', group: '按钮行为',
          label: loose?.title || spec?.title || action.target || '当前功能',
          desc: `${VERB_LABELS[action.verb] || action.verb} · 自定义参数`,
        });
      }
    }
    const targetSelect = createSearchableSelect({
      options, value: currentVal, ariaLabel: '具体做什么', placeholder: '搜索或选择功能…',
      onChange: (v) => {
        if (v === '__none__') {
          clearNodeAction(node);
          handlers.changed();
          handlers.rerender();
          return;
        }
        if (v === '__container__') {
          handlers.onConvertContainer?.(node.node_key);
          return;
        }
        if (v === '__custom__') return;
        const hit = options.find((o) => o.value === v);
        if (!hit?.choice) return;
        const ref = genActionRefFromChoice(hit.choice, action?.key || null);
        assignAction(node, ref);
        handlers.changed();
        handlers.rerender();
      },
    });

    actionSection.append(field('具体做什么', targetSelect.el, '只列出当前页面允许的功能，可输入关键词搜索；选中后下方显示该功能需要的参数。'));

    if (action) {
      const spec = findActionSpec(action.module_key, action.verb, action.target);
      if (action.verb === 'run') {
        const argFields = Array.isArray(spec?.arg_schema?.fields) ? spec.arg_schema.fields : [];
        if (argFields.length) {
          for (const f of argFields) {
            const key = f.key || f.name;
            if (!key) continue;
            const current = action.params?.[key] ?? '';
            if (f.kind === 'select' || f.type === 'select') {
              const selOpts = (f.options || []).map((o) => typeof o === 'object' ? { value: o.value, label: o.label || o.value } : { value: o, label: o });
              const selEl = selectEl(selOpts, current, (v) => {
                action.params = { ...(action.params || {}), [key]: v };
                handlers.changed();
              });
              actionSection.append(field(f.label || key, selEl, f.help || ''));
            } else {
              actionSection.append(field(f.label || key, input(current, (v) => {
                action.params = { ...(action.params || {}), [key]: v };
                handlers.changed();
              }, { placeholder: f.placeholder || '' }), f.help || ''));
            }
          }
        } else {
          actionSection.append(field('附加参数', input(action.params?.args ?? '', (v) => {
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
        actionSection.append(field(action.verb === 'open_webapp' ? '小程序链接' : '链接地址', input(action.target, (v) => {
          action.target = v;
          handlers.changed();
        }, { placeholder: 'https://...' })));
      } else if (action.verb === 'copy_text' || action.verb === 'text') {
        actionSection.append(field(action.verb === 'copy_text' ? '复制内容' : '显示文字', textarea(action.target, (v) => {
          action.target = v;
          handlers.changed();
        })));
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
        actionSection.append(h('div', { class: 'menu-field-help', text: action.verb === 'nav_back' ? '点击后返回上一页。' : '点击后回到这个 BOT 的首页。' }));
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
      handlers.changed();
      handlers.rerender();
    })));
  if (ruleMode === 'rollout') ruleGroup.append(field('开放比例（%）', rolloutInput));
  more.append(ruleGroup);
  scroll.append(more);

  const footer = h('div', { class: 'bot-inspector-actions' });
  if (container) footer.append(h('button', { type: 'button', class: 'btn btn-sm', text: '进入内部页', onclick: () => handlers.onEnterNode?.(node.node_key) }));
  if (depth < 3) footer.append(h('button', { type: 'button', class: 'btn btn-sm', text: '加子按钮', onclick: () => handlers.onAddChild?.(node.node_key) }));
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
      pk === 'root' ? null : h('p', { class: 'bot-inspector-path', text: pathText })));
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