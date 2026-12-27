import { h, toast } from '../../core.js';
import {
  editorState, pageById, buttonById, buttonsOfPage, allPages, pageLabel,
  setPageTitle, setPageBody, setButtonLabel, setButtonBinding, createPageFromButton,
  dynamicVarKeys, variableByKey, addInsertedVariable, removeInsertedVariable, deriveView,
  brandDraftOf, setBrandDraft,
} from './state.js';
import { createTokenEditor, createVarBar } from './token_editor.js';
import { attachReorderGesture } from './drag.js';

function field(label, control, help = '') {
  return h('label', { class: 'field menu-field' },
    h('span', { class: 'bot-field-label menu-field-label', text: label }),
    control,
    help ? h('span', { class: 'menu-field-help', text: help }) : null);
}

function selectEl(options, value, onChange, attrs = {}) {
  const sel = h('select', { class: 'input', ...attrs, onchange: (e) => onChange(e.target.value) });
  for (const opt of options) {
    const o = h('option', { value: opt.value, text: opt.label, disabled: Boolean(opt.disabled) });
    if (String(opt.value) === String(value ?? '')) o.selected = true;
    sel.append(o);
  }
  return sel;
}

function searchableSelect(options, value, onChange, attrs = {}, placeholder = '筛选...') {
  const sel = h('select', { class: 'input', ...attrs, onchange: (e) => onChange(e.target.value) });
  const fill = (q = '') => {
    const query = q.trim().toLowerCase();
    const current = sel.value || value || '';
    sel.replaceChildren();
    const list = options.filter((opt) => {
      if (!query || opt.value === current) return true;
      return String(opt.label).toLowerCase().includes(query) || String(opt.value).toLowerCase().includes(query);
    });
    for (const opt of list) {
      const o = h('option', { value: opt.value, text: opt.label, disabled: Boolean(opt.disabled) && opt.value !== current });
      if (String(opt.value) === String(current ?? '')) o.selected = true;
      sel.append(o);
    }
    if (list.some((opt) => String(opt.value) === String(current ?? ''))) sel.value = current;
  };
  fill('');
  const filter = h('input', {
    class: 'input menu-select-filter', type: 'search', placeholder,
    'aria-label': attrs['aria-label'] ? `${attrs['aria-label']}筛选` : '筛选选项',
    oninput: (e) => fill(e.target.value),
  });
  return h('div', { class: 'menu-search-select' }, filter, sel);
}

function renderPageSection(container, pageId, handlers) {
  container.replaceChildren();
  const page = pageById(pageId);
  if (!page) {
    container.append(h('div', { class: 'menu-button-empty', text: '选择或创建一个页面。' }));
    return;
  }
  const titleInput = h('input', {
    class: 'input', type: 'text', value: page.title || '', placeholder: '页面名称', maxlength: 48,
    'aria-label': '页面名称',
    oninput: (e) => { setPageTitle(pageId, e.target.value); handlers.rerender?.({ phone: true, outline: true, strip: true }); },
  });
  const dynKeys = dynamicVarKeys();
  const editor = createTokenEditor({
    value: page.body_template || '', placeholder: '编辑页面正文', ariaLabel: '页面正文',
    dynamicKeys: dynKeys, preview: () => editorState.preview,
    onInput: (v) => {
      setPageBody(pageId, v);
      handlers.rerender?.({ phone: true });
    },
  });
  const rerenderAfterSourceChange = () => {
    handlers.rerender?.({ inspector: true, phone: true });
  };
  const varBar = createVarBar(editor, '', dynKeys, {
    onAddDataSource: (key) => {
      addInsertedVariable(pageId, key);
      rerenderAfterSourceChange();
    },
  });
  const removeSource = (key) => {
    const current = pageById(pageId);
    if (!current) return;
    if (String(current.body_template || '').includes(`{${key}}`)) {
      toast(`正文仍在使用 {${key}}，请先从正文删除该变量。`, 'error');
      return;
    }
    const refs = buttonsOfPage(pageId).filter((b) => b.binding?.kind === 'variable' && b.binding.variable_key === key);
    if (refs.length) {
      toast(`仍有 ${refs.length} 个变量按钮引用「${key}」，请先删除或更换这些按钮。`, 'error');
      return;
    }
    removeInsertedVariable(pageId, key);
    rerenderAfterSourceChange();
  };
  const sources = h('div', { class: 'menu-datasource-row' },
    h('span', { class: 'bot-field-label menu-field-label', text: '页面数据源' }),
    h('div', { class: 'menu-datasource-chips' },
      ...(page.inserted_variables || []).map((key) => {
        const v = variableByKey(key);
        return h('span', { class: 'menu-datasource-chip', title: v?.description || key },
          h('span', { text: v?.title || key }),
          h('button', {
            type: 'button', class: 'menu-datasource-remove', text: '×',
            title: `移除动态变量数据源「${key}」`, 'aria-label': `移除动态变量数据源 ${key}`,
            onclick: (e) => { e.preventDefault(); e.stopPropagation(); removeSource(key); },
          }));
      }),
      (page.inserted_variables || []).length ? null : h('span', { class: 'menu-field-help', text: '正文未插入动态变量；可点击「＋ 数据源」仅添加为按钮数据源。' }),
    ),
  );
  container.append(
    field('页面名称', titleInput),
    h('span', { class: 'bot-field-label menu-page-body-label', text: '页面正文' }),
    editor.wrap,
    varBar,
    sources,
  );
}

function stripPageId() {
  return deriveView().currentPageId;
}

export function renderButtonStrip(container, handlers) {
  container.replaceChildren();
  const pageId = stripPageId();
  const list = pageId ? buttonsOfPage(pageId) : [];
  if (!list.length) { container.hidden = true; return; }
  container.hidden = false;
  const strip = h('div', { class: 'menu-button-strip', role: 'tablist' });
  for (const b of list) {
    const active = editorState.selectedButtonId === b.id;
    const tab = h('button', {
      type: 'button', role: 'tab', class: `menu-button-tab${active ? ' is-active' : ''}${b.enabled === false ? ' is-off' : ''}`,
      title: '左键定位配置，拖动排序，右键菜单',
      text: b.label || '未命名',
      onclick: () => handlers.onSelectButton?.(b.id),
      oncontextmenu: (ev) => {
        ev.preventDefault(); ev.stopPropagation();
        handlers.onSelectButton?.(b.id);
        handlers.onPhoneButtonContext?.(ev, b.id);
      },
    });
    attachReorderGesture(tab, {
      key: b.id, pageKey: b.page_id, orientation: 'horizontal',
      onDrop: (src, dst, placement) => handlers.onMoveButton?.(src, dst, placement),
    });
    strip.append(tab);
  }
  container.append(strip);
}

function pageOptionsFor(button) {
  return allPages().filter((p) => p.id !== button.page_id).map((p) => ({ value: p.id, label: pageLabel(p.id) }));
}

function renderButtonSection(container, handlers) {
  container.replaceChildren();
  const b = editorState.selectedButtonId ? buttonById(editorState.selectedButtonId) : null;
  if (!b || b.binding?.kind === 'variable') { container.hidden = true; return; }
  container.hidden = false;

  const labelInput = h('input', {
    class: 'input', type: 'text', value: b.label || '', placeholder: '按钮名', maxlength: 64,
    'aria-label': '按钮名',
    oninput: (e) => { setButtonLabel(b.id, e.target.value); handlers.rerender?.({ phone: true, outline: true, strip: true }); },
  });

  const kind = b.binding?.kind || 'unbound';
  const triggerSel = selectEl([
    { value: '', label: '请选择触发' },
    { value: 'page', label: '页面' },
    { value: 'action', label: '动作' },
    { value: 'url', label: '链接' },
  ], ['page', 'action', 'url'].includes(kind) ? kind : '', (val) => {
    if (val === 'page') setButtonBinding(b.id, { kind: 'page', page_id: '' });
    else if (val === 'action') setButtonBinding(b.id, { kind: 'action', action_id: '' });
    else if (val === 'url') setButtonBinding(b.id, { kind: 'url', url: '' });
    else setButtonBinding(b.id, { kind: 'unbound' });
    handlers.rerender?.({ inspector: true, phone: true, outline: true });
  }, { 'aria-label': '触发' });

  const wrap = h('div', { class: 'menu-button-fields' }, field('按钮名', labelInput), field('触发', triggerSel));

  if (kind === 'page') {
    const clean = [
      { value: '', label: '请选择页面' },
      { value: '__create__', label: '＋ 创建页面' },
      ...pageOptionsFor(b),
    ];
    const sel = searchableSelect(clean, b.binding.page_id || '', (val) => {
      if (!val) return;
      if (val === '__create__') {
        const newId = createPageFromButton(b.id);
        handlers.rerenderAll?.();
        if (newId) handlers.onRevealPage?.(newId);
        return;
      }
      setButtonBinding(b.id, { kind: 'page', page_id: val });
      handlers.rerenderAll?.();
    }, { 'aria-label': '页面选择器' }, '筛选页面（共 ' + (clean.length - 2) + ' 个）');
    wrap.append(field('页面选择器', sel));
  } else if (kind === 'action') {
    const actions = [...(editorState.catalog.actions || [])].filter((a) => a.binding_mode === 'direct').sort((a, b2) => a.title.localeCompare(b2.title));
    const sel = searchableSelect([
      { value: '', label: '请选择动作' },
      ...actions.map((a) => ({ value: a.id, label: `${a.title || a.id} · ${a.id}` })),
    ], b.binding.action_id || '', (val) => {
      if (!val) return;
      setButtonBinding(b.id, { kind: 'action', action_id: val });
      handlers.rerender?.({ phone: true, outline: true, strip: true });
    }, { 'aria-label': '动作选择器' }, '筛选动作（共 ' + actions.length + ' 个）');
    wrap.append(field('动作选择器', sel));
  } else if (kind === 'url') {
    const input = h('input', {
      class: 'input', type: 'text', value: b.binding.url || '', placeholder: 'https://', maxlength: 1024,
      'aria-label': '链接选择器',
      oninput: (e) => { setButtonBinding(b.id, { kind: 'url', url: e.target.value }); handlers.rerender?.({ phone: true, outline: true }); },
    });
    wrap.append(field('链接选择器', input));
  } else {
    wrap.append(h('div', { class: 'menu-field-help', text: '从「触发」选择页面、动作或链接。' }));
  }
  container.append(wrap);
}

export function renderInspector(rootEl, handlers = {}) {
  rootEl.replaceChildren();
  if (!editorState.doc) return;
  const card = h('div', { class: 'bot-inspector-card menu-inspector-card' });
  const pagePane = h('div', { class: 'menu-inspector-page' });
  const stripPane = h('div', { class: 'menu-button-strip-wrap' });
  const buttonPane = h('div', { class: 'menu-inspector-button' });
  card.append(pagePane, stripPane, buttonPane);
  rootEl.append(card);
  const pageId = deriveView().currentPageId;
  renderPageSection(pagePane, pageId, handlers);
  renderButtonStrip(stripPane, handlers);
  renderButtonSection(buttonPane, handlers);
}

// ============================================================================
// 品牌与身份（菜单 = 品牌）
// ============================================================================

/**
 * 「品牌与身份」表单：品牌名（必填，= 菜单名 = 选择器显示名，不插变量）/ 官方频道 / 菜单按钮文案。
 * creatingMenu 时走「新建菜单」（onCreateMenu），否则走「保存品牌」（onSaveBrand）。
 */
export function renderBrandSection(container, handlers = {}) {
  container.replaceChildren();
  const creating = Boolean(editorState.creatingMenu);
  const draft = brandDraftOf();
  const card = h('div', { class: 'bot-inspector-card menu-inspector-card menu-brand-card' });
  const headTitle = creating ? '新建品牌（菜单）' : '品牌与身份';
  const headHint = creating
    ? '品牌名 = 菜单名 = 左上角选择器里的显示名；保存后自动选中并回到 BOT 页。'
    : '品牌名 = 菜单名 = 左上角选择器里的显示名；不插变量。';

  const nameInput = h('input', {
    class: 'input', type: 'text', value: draft.brand_name || '', placeholder: '例如：搜搜',
    autocomplete: 'off', 'aria-label': '品牌名',
    oninput: (e) => {
      setBrandDraft({ brand_name: e.target.value });
      handlers.rerender?.({ phone: true, top: true });
    },
  });
  const channelInput = h('input', {
    class: 'input', type: 'text', value: draft.official_channel || '', placeholder: '@channel',
    autocomplete: 'off', 'aria-label': '官方频道',
    oninput: (e) => {
      setBrandDraft({ official_channel: e.target.value });
      handlers.rerender?.({ phone: true });
    },
  });
  const menuButtonInput = h('input', {
    class: 'input', type: 'text', value: draft.menu_button || '', placeholder: '{品牌}发现',
    autocomplete: 'off', 'aria-label': '菜单按钮文案',
    oninput: (e) => {
      setBrandDraft({ menu_button: e.target.value });
      handlers.rerender?.({ phone: true });
    },
  });

  const saveBtn = h('button', {
    type: 'button', class: 'btn btn-primary', text: creating ? '创建品牌' : '保存品牌',
    onclick: () => {
      const brand_name = String(nameInput.value || '').trim();
      if (!brand_name) { toast('品牌名不能为空', 'error'); nameInput.focus(); return; }
      if (creating) handlers.onCreateMenu?.();
      else handlers.onSaveBrand?.();
    },
  });

  card.append(
    h('div', { class: 'menu-brand-form' },
      h('div', { class: 'menu-brand-head' },
        h('b', { class: 'menu-brand-title', text: headTitle }),
        h('span', { class: 'menu-field-help', text: headHint })),
      field('品牌名（必填）', nameInput, '品牌名 = 菜单名 = 选择器显示名；纯文本，不插入变量。'),
      field('官方频道', channelInput, '每个品牌独立，关注奖励等文案会读取它。'),
      field('菜单按钮文案', menuButtonInput, 'Telegram 左下角按钮文案，默认 {品牌}发现；{品牌} 会展开成品牌名。'),
      h('div', { class: 'menu-brand-actions' }, saveBtn),
    ),
  );
  container.append(card);
  return container;
}
