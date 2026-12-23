import { h, s, safeUrl, toast } from '../../core.js';
import { editorState, nodeByKey, hasChildren, childrenOf } from './state.js';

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


function brandInitial() {
  const b = editorState.data && editorState.data.brand;
  const raw = (b && b.name) || editorState.bot || 'S';
  return Array.from(String(raw).replace(/^@/, ''))[0] || 'S';
}

function menuButtonText() {
  return (editorState.data && editorState.data.menu_button_text) || 'Menu';
}

function labelOfNode(node) {
  const icon = String(node.icon || '').trim();
  const label = String(node.label || '').trim();
  return icon && label ? `${icon} ${label}` : (icon || label || 'Button');
}

function pageQuote() {
  if ((editorState.pageKey || 'root') === 'root') return '/start';
  const node = editorState.selectedNodeKey ? nodeByKey(editorState.selectedNodeKey) : null;
  if (node && node.trigger === 'new_message') return labelOfNode(node);
  return '/start';
}

function disabledBySlot(pageKey) {
  const bySlot = new Map();
  for (const n of childrenOf(pageKey || 'root')) {
    if (n.enabled !== false) continue;
    const slot = Number(n.slot) || 0;
    if (!bySlot.has(slot)) bySlot.set(slot, []);
    bySlot.get(slot).push(n);
  }
  return [...bySlot.entries()].sort((a, b) => a[0] - b[0]).map((e) => e[1]);
}

export function renderPhone(root, handlers) {
  const pageKey = editorState.pageKey || 'root';
  const preview = editorState.preview || { text: 'Loading...', rows: [], hint_text: '' };
  const screen = h('div', { class: 'phone-screen' });
  screen.addEventListener('wheel', (e) => {
    const scroller = screen.querySelector('.phone-chat');
    if (!scroller) return;
    const max = scroller.scrollHeight - scroller.clientHeight;
    if (max <= 0) return;
    scroller.scrollTop = Math.max(0, Math.min(max, scroller.scrollTop + e.deltaY));
    e.preventDefault();
  }, { passive: false });

  const backDisabled = pageKey === 'root';
  screen.append(h('div', { class: 'phone-chat-head' },
    h('button', {
      type: 'button', class: 'phone-back', title: '返回上一级', 'aria-label': '返回上一级', text: '‹',
      disabled: backDisabled, onclick: () => handlers.onGoUp?.(),
    }),
    h('div', { class: 'phone-avatar', text: brandInitial() }),
    h('div', { class: 'phone-chat-title' },
      h('b', { text: `@${editorState.bot || 'bot'}` }),
      h('span', { text: 'Bot 主菜单 · 实时预览' })),
    h('span', { class: 'phone-head-ico', text: '🔍' }),
    h('span', { class: 'phone-head-ico', text: '⋮' })));

  const chat = h('div', {
    class: 'phone-chat',
    onclick: () => handlers.onStageClick?.(),
    oncontextmenu: (e) => { e.preventDefault(); handlers.onContextMenu?.(e, null); },
  });
  chat.append(h('div', { class: 'phone-out-row' },
    h('div', { class: 'phone-out-bubble' }, h('span', { text: '/start' }), h('small', { text: '✓✓' }))));

  const card = h('div', { class: 'phone-bot-card' });
  card.append(h('div', { class: 'phone-quote' },
    h('div', { class: 'phone-quote-name', text: '超级管理员' }),
    h('div', { class: 'phone-quote-text', text: pageQuote() })));
  const textEl = h('div', { class: 'phone-text' });
  renderTelegramHtml(textEl, preview.text || '（该页面暂无正文）');
  card.append(h('div', { class: 'phone-text-area' }, textEl));

  const kb = h('div', { class: 'phone-kb' });
  const shown = new Set();
  const rows = Array.isArray(preview.rows) ? preview.rows : [];
  for (const row of rows) {
    const rowEl = h('div', { class: 'phone-kb-row' });
    for (const btn of row) {
      const nk = btn.node_key || null;
      const node = nk ? nodeByKey(nk) : null;
      if (nk && node) shown.add(nk);
      const label = btn.text || (node ? labelOfNode(node) : 'Button');
      const btnEl = h('button', {
        type: 'button',
        class: 'phone-kb-btn' + (nk && editorState.selectedNodeKey === nk ? ' is-selected' : '') + (node && node.enabled === false ? ' is-off' : ''),
        'data-node-key': nk || '',
        title: nk ? '左键选择 / 进入；右键编辑' : '功能页内部按钮',
        onclick: (ev) => {
          ev.stopPropagation();
          if (nk) handlers.onPhoneButtonClick?.(nk);
          else handlers.onModuleButton?.(btn);
        },
        oncontextmenu: (ev) => {
          ev.preventDefault(); ev.stopPropagation();
          handlers.onContextMenu?.(ev, nk);
        },
      },
        h('span', { class: 'kb-label', text: label }),
        nk && hasChildren(nk) ? h('span', { class: 'kb-drill', text: '›' }) : null);
      rowEl.append(btnEl);
    }
    if (rowEl.childNodes.length) kb.append(rowEl);
  }
  for (const group of disabledBySlot(pageKey)) {
    const list = group.filter((n) => !shown.has(n.node_key));
    if (!list.length) continue;
    const rowEl = h('div', { class: 'phone-kb-row' });
    for (const node of list) {
      rowEl.append(h('button', {
        type: 'button', class: 'phone-kb-btn is-off' + (editorState.selectedNodeKey === node.node_key ? ' is-selected' : ''),
        'data-node-key': node.node_key, title: '已停用按钮（仍可编辑）',
        onclick: (ev) => { ev.stopPropagation(); handlers.onPhoneButtonClick?.(node.node_key); },
        oncontextmenu: (ev) => { ev.preventDefault(); ev.stopPropagation(); handlers.onContextMenu?.(ev, node.node_key); },
      }, h('span', { class: 'kb-label', text: labelOfNode(node) }), h('span', { class: 'kb-off-tag', text: '停用' })));
    }
    kb.append(rowEl);
  }
  if (!kb.childNodes.length) kb.append(h('div', { class: 'phone-hint-bubble', text: '当前页面暂无按钮，可右键或点击「添加按钮」创建。' }));
  card.append(kb);
  chat.append(card);

  if (pageKey === 'root' && preview.hint_text) {
    chat.append(h('div', { class: 'phone-bot-card phone-hint-card' },
      h('div', { class: 'phone-text-area' },
        h('div', { class: 'phone-text', text: preview.hint_text }))));
  }
  screen.append(chat);

  let keyboardOpen = true;
  try { keyboardOpen = localStorage.getItem('sousou.bot.keyboard_open') !== '0'; } catch (_) { /* ignore */ }
  const toggleKb = () => {
    keyboardOpen = !keyboardOpen;
    try { localStorage.setItem('sousou.bot.keyboard_open', keyboardOpen ? '1' : '0'); } catch (_) { /* ignore */ }
    handlers.rerenderPhone?.();
  };
  const tgIco = (children) => s('svg', {
    viewBox: '0 0 24 24', width: 19, height: 19, fill: 'none', stroke: 'currentColor',
    'stroke-width': 1.7, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true',
  }, ...children);

  const menuBtn = h('button', {
    type: 'button', class: 'phone-bot-chip', text: menuButtonText(),
    title: 'BotMenuButton（setChatMenuButton）',
    'aria-label': `左下角按钮 ${menuButtonText()}`,
    onclick: (e) => { e.stopPropagation(); },
  });
  const attachBtn = h('button', {
    type: 'button', class: 'phone-input-ico', title: '附件（Telegram 客户端原生按钮）', 'aria-label': '附件',
    onclick: () => toast('附件按钮由 Telegram 客户端提供，不属于 Bot 配置'),
  }, tgIco([s('path', { d: 'M21.4 11.05 12.2 20.25a5.5 5.5 0 0 1-7.78-7.78l9.2-9.2a3.67 3.67 0 1 1 5.18 5.19l-9.19 9.2a1.83 1.83 0 0 1-2.59-2.6l8.49-8.48' })]));
  const composerInput = h('input', {
    type: 'text', class: 'phone-input',
    placeholder: keyboardOpen ? (editorState.schema.input_field_placeholder || '🔍 输入关键词搜索...') : '输入消息...',
    'aria-label': '在预览手机中输入消息或命令', autocomplete: 'off',
  });
  composerInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      if (composerInput.value.trim()) toast('草稿预览只展示当前菜单；输入搜索请在已发布的 BOT 中测试。');
    }
  });
  const kbToggle = h('button', {
    type: 'button',
    class: `phone-input-ico phone-kb-toggle${keyboardOpen ? ' is-open' : ''}`,
    title: keyboardOpen ? '收起键盘（ReplyKeyboardMarkup）' : '展开键盘（ReplyKeyboardMarkup）',
    'aria-label': keyboardOpen ? '收起键盘' : '展开键盘',
    onclick: toggleKb,
  }, keyboardOpen
    ? tgIco([s('rect', { x: 3, y: 5, width: 18, height: 14, rx: 3 }), s('path', { d: 'm8 10.5 4 4 4-4' })])
    : tgIco([s('rect', { x: 3, y: 5, width: 18, height: 14, rx: 3 }), s('path', { d: 'M8 10h.01M12 10h.01M16 10h.01M8 14h.01M12 14h.01M16 14h.01' })]));
  const emojiBtn = h('button', {
    type: 'button', class: 'phone-input-ico', title: '表情（Telegram 客户端原生按钮）', 'aria-label': '表情',
    onclick: () => toast('表情面板由 Telegram 客户端提供'),
  }, tgIco([s('circle', { cx: 12, cy: 12, r: 9 }), s('path', { d: 'M8.4 14.2c.9 1.4 2.1 2.1 3.6 2.1s2.7-.7 3.6-2.1M9 9.6h.01M15 9.6h.01' })]));
  const micBtn = h('button', {
    type: 'button', class: 'phone-input-ico', title: '语音消息（Telegram 客户端原生按钮）', 'aria-label': '语音消息',
    onclick: () => toast('麦克风由 Telegram 客户端提供，不属于 Bot 配置'),
  }, tgIco([s('rect', { x: 9, y: 3, width: 6, height: 11, rx: 3 }), s('path', { d: 'M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21' })]));

  const replyItems = (Array.isArray(editorState.schema.reply_keyboard) && editorState.schema.reply_keyboard.length)
    ? editorState.schema.reply_keyboard
    : [{ label: '🏠 首页' }, { label: '🧭 发现' }, { label: '👤 我的' }];
  const replyRow = keyboardOpen && replyItems.length
    ? h('div', { class: 'phone-reply-kb' }, replyItems.map((item) => h('button', {
        type: 'button', class: 'phone-reply-btn', text: item.label || 'Button',
        title: `ReplyKeyboardMarkup${item.capability ? ` → ${item.capability}` : ''}`,
        onclick: () => toast(`ReplyKeyboard：${item.label || ''}`),
      })))
    : null;

  screen.append(h('div', { class: 'phone-composer-wrap' },
    h('div', { class: 'phone-compose' }, menuBtn, attachBtn, composerInput, kbToggle, keyboardOpen ? null : emojiBtn, micBtn),
    replyRow));

  root.replaceChildren(h('div', { class: 'phone-shell' }, screen));
}