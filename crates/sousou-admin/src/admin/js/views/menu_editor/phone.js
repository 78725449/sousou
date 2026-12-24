import { h, s, safeUrl, toast } from '../../core.js';
import { editorState, nodeByKey, hasChildren, childrenOf } from './state.js';
import { expandBrandText } from './token_editor.js';

let composerDraft = '';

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
  return icon && label ? `${icon} ${label}` : (icon || label || '未命名按钮');
}

function pageQuote() {
  if ((editorState.pageKey || 'root') === 'root') return '/start';
  const node = editorState.selectedNodeKey ? nodeByKey(editorState.selectedNodeKey) : null;
  if (node && node.trigger === 'new_message') return labelOfNode(node);
  return '/start';
}


function profileDisplayValue(key) {
  const data = editorState.profileData || {};
  const form = editorState.profileForm || {};
  const raw = String(form[key] || '').trim();
  const fallback = String((data.defaults && data.defaults[key]) || '');
  return expandBrandText(raw || fallback);
}

function renderProfilePhone(root, handlers) {
  const data = editorState.profileData || {};
  const username = data.username || editorState.bot || 'bot';
  const brandLetter = brandInitial();
  const displayName = profileDisplayValue('name') || `@${username}`;
  const shortDesc = profileDisplayValue('short_description');
  const desc = profileDisplayValue('description');
  const screen = h('div', { class: 'phone-screen' });
  screen.append(
    h('div', { class: 'phone-chat-head phone-profile-head' },
      h('button', {
        type: 'button', class: 'phone-back', text: '‹', title: '返回聊天', 'aria-label': '返回聊天',
        onclick: () => handlers.onCloseProfile?.(),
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
  root.replaceChildren(h('div', { class: 'phone-shell' }, screen));
}

export function renderPhone(root, handlers) {
  if (editorState.profileOpen) { renderProfilePhone(root, handlers); return; }
  const pageKey = editorState.pageKey || 'root';
  const live = editorState.livePreview;
  const isLive = Boolean(live);
  const preview = (live && live.page) || editorState.preview || { text: 'Loading...', rows: [], hint_text: '' };
  const screen = h('div', { class: 'phone-screen' });
  screen.addEventListener('wheel', (e) => {
    const scroller = screen.querySelector('.phone-chat');
    if (!scroller) return;
    const max = scroller.scrollHeight - scroller.clientHeight;
    if (max <= 0) return;
    scroller.scrollTop = Math.max(0, Math.min(max, scroller.scrollTop + e.deltaY));
    e.preventDefault();
  }, { passive: false });

  const backDisabled = !isLive && pageKey === 'root';
  screen.append(h('div', { class: 'phone-chat-head' },
    h('button', {
      type: 'button', class: 'phone-back', title: '返回上一级', 'aria-label': '返回上一级', text: '‹',
      disabled: backDisabled, onclick: () => handlers.onPhoneBack?.(),
    }),
    h('div', {
      class: 'phone-avatar', text: brandInitial(), title: '点击查看 Bot 资料页', role: 'button', tabindex: '0',
      onclick: () => handlers.onOpenProfile?.(),
    }),
    h('div', { class: 'phone-chat-title' },
      h('b', { text: `@${editorState.bot || 'bot'}` }),
      h('span', { text: isLive ? `实时交互${live.label ? ' · ' + live.label : ''}` : 'Bot 主菜单 · 实时预览' })),
    h('span', { class: 'phone-head-ico', text: '🔍' }),
    isLive
      ? h('button', { type: 'button', class: 'phone-head-exit', text: '↩ 编排', title: '退出实时预览，返回编排', onclick: () => handlers.onExitLive?.() })
      : h('span', { class: 'phone-head-ico', text: '⋮' })));

  const chat = h('div', {
    class: 'phone-chat',
    onclick: () => { if (!isLive) handlers.onStageClick?.(); },
    oncontextmenu: (e) => { e.preventDefault(); if (!isLive) handlers.onContextMenu?.(e, null); },
  });
  const initialText = isLive && live.kind === 'message' && live.input ? live.input : '/start';
  chat.append(h('div', { class: 'phone-out-row' },
    h('div', { class: 'phone-out-bubble' }, h('span', { text: initialText }), h('small', { text: '✓✓' }))));

  const card = h('div', { class: 'phone-bot-card' });
  card.append(h('div', { class: 'phone-quote' },
    h('div', { class: 'phone-quote-name', text: '超级管理员' }),
    h('div', { class: 'phone-quote-text', text: live && live.kind === 'message' && live.input ? live.input : pageQuote() })));
  const textEl = h('div', { class: 'phone-text' });
  renderTelegramHtml(textEl, preview.text || '（该页面暂无正文）');
  card.append(h('div', { class: 'phone-text-area' }, textEl));

  const kb = h('div', { class: 'phone-kb' });
  const shown = new Set();
  const rows = Array.isArray(preview.rows) ? preview.rows : [];
  for (const row of rows) {
    const rowEl = h('div', { class: 'phone-kb-row' });
    for (const btn of row) {
      const nk = !isLive ? (btn.node_key || null) : null;
      const node = nk ? nodeByKey(nk) : null;
      if (nk && node) shown.add(nk);
      const label = node ? labelOfNode(node) : (btn.text || '未命名按钮');
      const btnEl = h('button', {
        type: 'button',
        class: 'phone-kb-btn' + (nk && editorState.selectedNodeKey === nk ? ' is-selected' : '') + (node && node.enabled === false ? ' is-off' : '') + (!nk ? ' is-real' : '') + (node && !node.action_key && !hasChildren(nk) ? ' is-draft' : ''),
        'data-node-key': nk || '',
        title: nk ? '左键选择 / 进入；右键编辑' : (isLive ? '实时预览按钮' : '页面功能按钮'),
        onclick: (ev) => {
          ev.stopPropagation();
          if (nk) handlers.onPhoneButtonClick?.(nk);
          else handlers.onModuleButton?.(btn);
        },
        oncontextmenu: (ev) => {
          ev.preventDefault(); ev.stopPropagation();
          if (nk) handlers.onContextMenu?.(ev, nk);
        },
      },
        h('span', { class: 'kb-label', text: label }),
        nk && hasChildren(nk) ? h('span', { class: 'kb-drill', text: '›' }) : null);
      rowEl.append(btnEl);
    }
    if (rowEl.childNodes.length) kb.append(rowEl);
  }
  if (!isLive) {
    const bySlot = new Map();
    for (const node of childrenOf(pageKey)) {
      if (shown.has(node.node_key)) continue;
      const slot = Number(node.slot) || 0;
      if (!bySlot.has(slot)) bySlot.set(slot, []);
      bySlot.get(slot).push(node);
    }
    for (const list of [...bySlot.entries()].sort((a, b) => a[0] - b[0]).map((e) => e[1])) {
      if (!list.length) continue;
      const rowEl = h('div', { class: 'phone-kb-row' });
      for (const node of list) {
        const off = node.enabled === false;
        rowEl.append(h('button', {
          type: 'button',
          class: 'phone-kb-btn' + (off ? ' is-off' : (!node.action_key && !hasChildren(node.node_key) ? ' is-draft' : '')) + (editorState.selectedNodeKey === node.node_key ? ' is-selected' : ''),
          'data-node-key': node.node_key,
          title: off ? '已停用按钮（仍可编辑）' : '未配置功能的按钮（点击编辑）',
          onclick: (ev) => { ev.stopPropagation(); handlers.onPhoneButtonClick?.(node.node_key); },
          oncontextmenu: (ev) => { ev.preventDefault(); ev.stopPropagation(); handlers.onContextMenu?.(ev, node.node_key); },
        },
          h('span', { class: 'kb-label', text: labelOfNode(node) }),
          hasChildren(node.node_key) ? h('span', { class: 'kb-drill', text: '›' }) : null,
          off ? h('span', { class: 'kb-off-tag', text: '停用' }) : null));
      }
      kb.append(rowEl);
    }
  }
  if (!kb.childNodes.length && !isLive) kb.append(h('div', { class: 'phone-hint-bubble', text: '当前页面暂无按钮，可右键空白处创建。' }));
  card.append(kb);
  chat.append(card);

  if (!isLive && pageKey === 'root' && preview.hint_text) {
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
    type: 'button', class: 'phone-bot-chip' + (editorState.menuButtonOpen ? ' is-selected' : ''), text: menuButtonText(),
    title: '点击编辑左下角按钮模板（setChatMenuButton）',
    'aria-label': `左下角按钮 ${menuButtonText()}`,
    onclick: (e) => { e.stopPropagation(); handlers.onOpenMenuButton?.(); },
  });
  const attachBtn = h('button', {
    type: 'button', class: 'phone-input-ico', title: '附件（Telegram 客户端原生按钮）', 'aria-label': '附件',
    onclick: () => toast('附件按钮由 Telegram 客户端提供，不属于 Bot 配置'),
  }, tgIco([s('path', { d: 'M21.4 11.05 12.2 20.25a5.5 5.5 0 0 1-7.78-7.78l9.2-9.2a3.67 3.67 0 1 1 5.18 5.19l-9.19 9.2a1.83 1.83 0 0 1-2.59-2.6l8.49-8.48' })]));
  const composerInput = h('input', {
    type: 'text', class: 'phone-input', value: composerDraft,
    placeholder: keyboardOpen ? (editorState.schema.input_field_placeholder || '🔍 输入关键词搜索...') : '输入消息...',
    'aria-label': '在预览手机中输入消息或命令', autocomplete: 'off',
  });
  composerInput.addEventListener('input', () => { composerDraft = composerInput.value; });
  composerInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      const raw = composerInput.value.trim();
      if (!raw) return;
      composerDraft = '';
      composerInput.value = '';
      if (handlers.onSimulateInput) handlers.onSimulateInput(raw);
      else toast('发送预览暂不可用');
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
        type: 'button', class: 'phone-reply-btn', text: item.label || '未命名按钮',
        title: `ReplyKeyboardMarkup${item.capability ? ` → ${item.capability}` : ''}`,
        onclick: () => { if (handlers.onSimulateInput) handlers.onSimulateInput(item.label || ''); },
      })))
    : null;

  screen.append(h('div', { class: 'phone-composer-wrap' },
    h('div', { class: 'phone-compose' }, menuBtn, attachBtn, composerInput, kbToggle, keyboardOpen ? null : emojiBtn, micBtn),
    replyRow));

  root.replaceChildren(h('div', { class: 'phone-shell' }, screen));
}