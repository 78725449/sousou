import { h } from '../../core.js';
import { hasChildren, nodeByKey, nodeDepth } from './state.js';

let closeCurrent = null;

export function closeContextMenu() {
  if (closeCurrent) { closeCurrent(); closeCurrent = null; }
}

export function showContextMenu(ev, nodeKey, handlers) {
  closeContextMenu();
  const node = nodeKey ? nodeByKey(nodeKey) : null;
  const depth = node ? nodeDepth(node.node_key) : 1;
  const items = [];
  const add = (label, fn, opts = {}) => items.push({ label, fn, ...opts });
  const sep = () => items.push({ separator: true });

  if (node) {
    if (hasChildren(node.node_key)) add('进入内部页', () => handlers.onEnterNode?.(node.node_key));
    if (depth < 3) add('加子按钮', () => handlers.onAddChild?.(node.node_key));
    add('在此后插入', () => handlers.onInsertAfter?.(node.node_key, false));
    add('下方新起一行', () => handlers.onInsertAfter?.(node.node_key, true));
    add('复制按钮', () => handlers.onDuplicate?.(node.node_key));
    add(node.enabled === false ? '恢复显示' : '隐藏按钮', () => handlers.onToggleHidden?.(node.node_key));
    sep();
    add('＋ 返回上一页', () => handlers.onQuickNav?.(node.node_key, 'nav_back'));
    add('＋ 返回首页', () => handlers.onQuickNav?.(node.node_key, 'nav_home'));
    sep();
    add('删除按钮', () => handlers.onDelete?.(node.node_key), { danger: true });
  } else {
    add('＋ 新建按钮', () => handlers.onAddButton?.());
    sep();
    add('＋ 返回上一页', () => handlers.onQuickNav?.(null, 'nav_back'));
    add('＋ 返回首页', () => handlers.onQuickNav?.(null, 'nav_home'));
  }

  const menu = h('div', { class: 'phone-ctx-menu', role: 'menu' });
  for (const item of items) {
    if (item.separator) { menu.append(h('div', { class: 'phone-ctx-sep' })); continue; }
    menu.append(h('button', {
      type: 'button',
      class: `phone-ctx-item${item.danger ? ' danger' : ''}`,
      text: item.label,
      onclick: (e) => { e.stopPropagation(); closeContextMenu(); item.fn(); },
    }));
  }
  document.body.append(menu);
  const rect = menu.getBoundingClientRect();
  const x = Math.min(ev.clientX, window.innerWidth - rect.width - 8);
  const y = Math.min(ev.clientY, window.innerHeight - rect.height - 8);
  menu.style.left = `${Math.max(8, x)}px`;
  menu.style.top = `${Math.max(8, y)}px`;

  const onDoc = (e) => { if (!menu.contains(e.target)) closeContextMenu(); };
  const onKey = (e) => { if (e.key === 'Escape') closeContextMenu(); };
  setTimeout(() => {
    document.addEventListener('mousedown', onDoc, true);
    document.addEventListener('keydown', onKey, true);
  }, 0);
  closeCurrent = () => {
    document.removeEventListener('mousedown', onDoc, true);
    document.removeEventListener('keydown', onKey, true);
    menu.remove();
  };
}
