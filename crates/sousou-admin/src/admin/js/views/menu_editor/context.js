import { h } from '../../core.js';
import { editorState, buttonById, templateTitle, variableTemplates } from './state.js';

let closeCurrent = null;

export function closeContextMenu() {
  if (closeCurrent) { const fn = closeCurrent; closeCurrent = null; fn(); }
}

function placeMenu(el, x, y) {
  document.body.append(el);
  const rect = el.getBoundingClientRect();
  const left = Math.max(6, Math.min(x, window.innerWidth - rect.width - 8));
  const top = Math.max(6, Math.min(y, window.innerHeight - rect.height - 8));
  el.style.left = `${left}px`;
  el.style.top = `${top}px`;
  return el;
}

function buildMenu(items, x, y) {
  const el = h('div', { class: 'phone-ctx-menu', role: 'menu' });
  let openSub = null;
  const closeSub = () => { if (openSub) { openSub.close(); openSub = null; } };
  for (const item of items) {
    if (item.separator) { el.append(h('div', { class: 'menu-ctx-sep' })); continue; }
    const btn = h('button', {
      type: 'button', class: `phone-ctx-item${item.danger ? ' danger' : ''}`, role: 'menuitem',
      disabled: Boolean(item.disabled),
      title: item.hint || '',
      onclick: (ev) => {
        ev.preventDefault(); ev.stopPropagation();
        if (item.submenu) {
          ev.stopImmediatePropagation();
          if (openSub) { closeSub(); return; }
          const sub = buildMenu(item.submenu(), 0, 0);
          sub.el.classList.add('phone-ctx-submenu');
          const rect = btn.getBoundingClientRect();
          placeMenu(sub.el, Math.min(window.innerWidth - 190, rect.right + 4), rect.top);
          openSub = sub;
          return;
        }
        const fn = item.fn;
        closeCurrent?.();
        fn?.();
      },
    });
    btn.append(h('span', { class: 'phone-ctx-label', text: item.label }));
    if (item.submenu) btn.append(h('span', { class: 'phone-ctx-arrow', text: '›' }));
    if (item.hint && !item.submenu) btn.append(h('span', { class: 'phone-ctx-hint', text: item.hint }));
    el.append(btn);
  }
  if (x != null) placeMenu(el, x, y);
  return { el, close: () => { closeSub(); el.remove(); } };
}

function installDismiss(built) {
  const onDoc = (e) => {
    if (e.target.closest?.('.phone-ctx-menu')) return;
    closeContextMenu();
  };
  const onKey = (e) => { if (e.key === 'Escape') closeContextMenu(); };
  setTimeout(() => {
    document.addEventListener('mousedown', onDoc, true);
    document.addEventListener('keydown', onKey, true);
  }, 0);
  closeCurrent = () => {
    built.close();
    document.removeEventListener('mousedown', onDoc, true);
    document.removeEventListener('keydown', onKey, true);
  };
}

export function showCommandMenu(ev, command, handlers) {
  ev.preventDefault(); ev.stopPropagation();
  closeContextMenu();
  const items = [
    { label: '引用回复', fn: () => handlers.onQuoteReply?.(command) },
  ];
  const built = buildMenu(items, ev.clientX, ev.clientY);
  installDismiss(built);
}

function inlineVariableItems(pageId, anchorButtonId, handlers) {
  const page = editorState.doc?.pages?.[pageId];
  if (!page) return [];
  const items = [];
  for (const key of page.inserted_variables || []) {
    const templates = variableTemplates(key);
    for (const tpl of templates) {
      items.push({
        label: tpl.title || templateTitle(key, tpl.key),
        hint: key,
        fn: () => handlers.onCreateVariableButton?.(pageId, key, tpl.key, anchorButtonId),
      });
    }
  }
  if (!items.length) items.push({ label: '当前页面正文未插入动态变量', disabled: true });
  return items;
}

export function showPageCreateMenu(ev, pageId, anchorButtonId, handlers) {
  ev.preventDefault(); ev.stopPropagation();
  closeContextMenu();
  const page = editorState.doc?.pages?.[pageId];
  const items = [
    { label: '创建按钮', fn: () => handlers.onCreateButton?.(pageId, anchorButtonId) },
  ];
  if (page && (page.inserted_variables || []).length) {
    items.push({ label: '内联变量', submenu: () => inlineVariableItems(pageId, anchorButtonId, handlers) });
  } else {
    items.push({ label: '内联变量', disabled: true, hint: '正文先插入动态变量' });
  }
  if (anchorButtonId) {
    const b = buttonById(anchorButtonId);
    items.push({ separator: true });
    items.push({ label: '复制按钮', fn: () => handlers.onDuplicateButton?.(anchorButtonId) });
    items.push({ label: b?.enabled === false ? '恢复显示' : '隐藏按钮', fn: () => handlers.onToggleHidden?.(anchorButtonId) });
    items.push({ separator: true });
    items.push({ label: '删除按钮', danger: true, fn: () => handlers.onDeleteButton?.(anchorButtonId) });
  }
  const built = buildMenu(items, ev.clientX, ev.clientY);
  installDismiss(built);
}

export function showButtonMenu(ev, buttonId, handlers) {
  const b = buttonById(buttonId);
  if (!b) return;
  showPageCreateMenu(ev, b.page_id, buttonId, handlers);
}
