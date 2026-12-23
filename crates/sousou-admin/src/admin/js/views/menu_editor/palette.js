import { h } from '../../core.js';
import { editorState, allChoices, scopeTheme } from './state.js';

export function openPalette({ pageKey, onPick }) {
  const choices = allChoices(pageKey);
  const scope = scopeTheme(pageKey);
  const groups = new Map();
  const themeTitle = (theme) => {
    if (theme === 'system') return '系统导航与通用';
    const m = (editorState.schema.modules || []).find((x) => x.theme === theme || x.key === theme);
    return m?.title || theme || '其他';
  };
  for (const c of choices) {
    const theme = c.theme || 'system';
    if (!groups.has(theme)) groups.set(theme, []);
    groups.get(theme).push(c);
  }
  const groupList = [{ key: 'blank', title: '空白按钮', items: [{ blank: true, title: '先建按钮，稍后设置功能', description: '创建后自动选中，在右侧配置点了之后做什么' }] }];
  const orderedThemes = [...groups.keys()].sort((a, b) => (a === 'system' ? 1 : b === 'system' ? -1 : 0));
  for (const theme of orderedThemes) groupList.push({ key: theme, title: themeTitle(theme), items: groups.get(theme) });

  let active = 'all';
  let query = '';
  const modal = h('div', { class: 'menu-palette-backdrop' });
  const panel = h('div', { class: 'menu-palette', role: 'dialog', 'aria-label': '选择按钮功能' });
  const close = () => modal.remove();
  const left = h('div', { class: 'menu-palette-side' });
  const right = h('div', { class: 'menu-palette-main' });
  const search = h('input', { class: 'input', type: 'search', placeholder: '搜索功能，例如：发现、充值、返回首页' });
  const list = h('div', { class: 'menu-palette-list' });

  const renderList = () => {
    list.replaceChildren();
    const q = query.trim().toLowerCase();
    let count = 0;
    for (const g of groupList) {
      if (active !== 'all' && active !== g.key) continue;
      const items = g.items.filter((it) => !q || `${it.title} ${it.description || ''}`.toLowerCase().includes(q));
      if (!items.length) continue;
      const sec = h('div', { class: 'menu-palette-group' }, h('div', { class: 'menu-palette-group-title', text: g.title }));
      const grid = h('div', { class: 'menu-palette-grid' });
      for (const it of items) {
        count += 1;
        const planned = it.status === 'planned';
        const btn = h('button', {
          type: 'button', class: `menu-palette-item${planned ? ' is-disabled' : ''}`,
          disabled: planned,
          onclick: () => { if (planned) return; close(); onPick(it.blank ? null : it); },
        },
          h('b', { text: it.title || '未命名' }),
          it.description ? h('span', { text: it.description }) : null,
          planned ? h('em', { text: '暂未开放' }) : null);
        grid.append(btn);
      }
      sec.append(grid);
      list.append(sec);
    }
    if (!count) list.append(h('div', { class: 'menu-empty', text: '没有找到可用功能，换个词试试。' }));
  };

  const renderSide = () => {
    left.replaceChildren();
    const all = h('button', { type: 'button', class: `menu-palette-cat${active === 'all' ? ' is-active' : ''}`, text: '全部功能', onclick: () => { active = 'all'; renderSide(); renderList(); } });
    left.append(all);
    for (const g of groupList) {
      const btn = h('button', { type: 'button', class: `menu-palette-cat${active === g.key ? ' is-active' : ''}`, text: g.title, onclick: () => { active = g.key; renderSide(); renderList(); } });
      left.append(btn);
    }
  };

  search.addEventListener('input', () => { query = search.value; renderList(); });
  const head = h('div', { class: 'menu-palette-head' },
    h('div', {},
      h('b', { text: '添加按钮' }),
      h('span', { text: scope ? '只显示当前页面允许的功能；返回/首页始终可选' : '选择点了之后要做什么；也可以先建空白按钮' })),
    h('button', { type: 'button', class: 'btn btn-sm', text: '关闭', onclick: close }));
  const body = h('div', { class: 'menu-palette-body' }, left, right);
  right.append(search, list);
  panel.append(head, body);
  modal.append(panel);
  modal.addEventListener('mousedown', (e) => { if (e.target === modal) close(); });
  document.addEventListener('keydown', function onKey(e) {
    if (e.key === 'Escape') { close(); document.removeEventListener('keydown', onKey); }
  });
  document.body.append(modal);
  renderSide(); renderList();
  setTimeout(() => search.focus(), 0);
}
