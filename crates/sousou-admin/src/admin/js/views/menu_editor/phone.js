import { h, safeUrl } from '../../core.js';
import { editorState, hasChildren, nodeByKey, pathTrail } from './state.js';

function decodeEntities(text) {
  return String(text == null ? '' : text)
    .replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"')
    .replace(/&#39;|&#x27;/g, "'").replace(/&amp;/g, '&');
}

export function renderTelegramHtml(container, raw) {
  const html = String(raw == null ? '' : raw).replace(/\r\n/g, '\n');
  const allowed = { b: 'strong', strong: 'strong', i: 'em', em: 'em', u: 'u', s: 's', strike: 's', del: 's', code: 'code', pre: 'pre', blockquote: 'blockquote', a: 'a' };
  const stack = [{ tag: '', el: container }];
  const cur = () => stack[stack.length - 1].el;
  const pushText = (txt) => { if (txt) cur().append(document.createTextNode(decodeEntities(txt))); };
  const re = /<(\/?)([a-zA-Z0-9]+)([^>]*)>/g;
  let last = 0; let m;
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
        if (href) { el.setAttribute('href', href); el.setAttribute('target', '_blank'); el.setAttribute('rel', 'noopener noreferrer'); }
      }
      cur().append(el); stack.push({ tag, el });
    } else {
      for (let i = stack.length - 1; i >= 1; i -= 1) {
        if (stack[i].tag === tag) { stack.length = i; break; }
      }
    }
  }
  pushText(html.slice(last));
  return container;
}

function buttonClass(node) {
  const style = node?.style?.button_style || 'default';
  return `menu-phone-btn menu-phone-btn-${style}`;
}

function buttonLabel(btn, node) {
  if (node) return `${String(node.icon || '').trim()} ${String(node.label || '').trim()}`.trim() || '未命名按钮';
  return btn?.text || '按钮';
}

export function renderPhone(root, handlers) {
  const doc = editorState.doc;
  const preview = editorState.preview || { text: '加载真实预览中…', rows: [] };
  const trail = pathTrail(editorState.pageKey);
  const crumbs = ['根菜单', ...trail.map((n) => `${n.icon || ''}${n.label || '未命名'}`.trim())];

  const header = h('div', { class: 'menu-phone-head' },
    h('div', { class: 'menu-phone-top' },
      h('span', { class: 'menu-phone-bot', text: `@${editorState.bot || '未选择 BOT'}` }),
      h('span', { class: 'menu-phone-status', text: editorState.saving ? '保存中…' : '实时预览' })),
    h('div', { class: 'menu-phone-crumbs' },
      ...crumbs.flatMap((c, i) => [i ? h('span', { class: 'menu-crumb-sep', text: '›' }) : null, h('span', { class: 'menu-crumb', text: c })])));

  const body = h('div', { class: 'menu-phone-body' });
  renderTelegramHtml(body, preview.text || '（没有正文）');

  const keyboard = h('div', { class: 'menu-phone-keyboard' });
  const rows = Array.isArray(preview.rows) ? preview.rows : [];
  if (!rows.length) {
    keyboard.append(h('div', { class: 'menu-phone-empty-hint', text: '当前页面还没有按钮，右键手机屏或点击下方「添加按钮」开始。' }));
  }
  for (const row of rows) {
    const rowEl = h('div', { class: 'menu-phone-row' });
    for (const btn of row) {
      const nk = btn.node_key || null;
      const node = nk ? nodeByKey(nk) : null;
      const label = buttonLabel(btn, node);
      const el = h('button', {
        type: 'button',
        class: `${buttonClass(node)}${editorState.selectedNodeKey === nk ? ' is-selected' : ''}`,
        title: nk ? (hasChildren(nk) ? '点击进入内部页；右键编辑' : '点击选择；右键编辑') : '功能页内部按钮（由模块提供）',
        'data-node-key': nk || '',
        onclick: (ev) => {
          ev.stopPropagation();
          if (!nk) { handlers.onModuleButton?.(btn); return; }
          handlers.onPhoneButtonClick?.(nk);
        },
        oncontextmenu: (ev) => {
          ev.preventDefault(); ev.stopPropagation();
          if (nk) handlers.onContextMenu?.(ev, nk);
          else handlers.onContextMenu?.(ev, null);
        },
      }, label);
      rowEl.append(el);
    }
    keyboard.append(rowEl);
  }

  const stage = h('div', {
    class: 'menu-phone-stage',
    oncontextmenu: (ev) => { ev.preventDefault(); handlers.onContextMenu?.(ev, null); },
    onclick: () => handlers.onStageClick?.(),
  },
    h('div', { class: 'menu-phone-frame' },
      h('div', { class: 'menu-phone-notch' }),
      header,
      h('div', { class: 'menu-phone-screen' }, body, keyboard)),
    h('div', { class: 'menu-phone-tools' },
      h('button', { type: 'button', class: 'btn btn-sm btn-primary', text: '＋ 添加按钮', onclick: (ev) => { ev.stopPropagation(); handlers.onAddButton?.(); } }),
      h('span', { class: 'menu-phone-tip', text: '右键手机屏空白或按钮可快速新建 / 插入 / 删除' })));

  root.append(stage);
}
