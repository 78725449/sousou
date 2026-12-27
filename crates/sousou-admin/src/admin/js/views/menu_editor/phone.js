import { h, safeUrl, toast } from '../../core.js';
import {
  editorState, pageById, buttonsOfPage,
  commandsForChannel, templateTitle, variableByKey,
} from './state.js';
import { attachReorderGesture } from './drag.js';
import { expandBrandText } from './token_editor.js';

let composerDraft = '';
let lastFocus = null;

function decodeTelegramEntities(text) {
  return String(text == null ? '' : text)
    .replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"')
    .replace(/&#39;|&#x27;/g, "'").replace(/&amp;/g, '&');
}

function renderTelegramHtml(container, raw) {
  const html = String(raw == null ? '' : raw).replace(/\r\n/g, '\n');
  const allowed = { b: 'strong', strong: 'strong', i: 'em', em: 'em', u: 'u', s: 's', strike: 's', del: 's', code: 'code', pre: 'pre', blockquote: 'blockquote', a: 'a' };
  const stack = [{ tag: '', el: container }];
  const cur = () => stack[stack.length - 1].el;
  const pushText = (txt) => { if (txt) cur().append(document.createTextNode(decodeTelegramEntities(txt))); };
  const re = /<(\/?)([a-zA-Z0-9]+)([^>]*)>/g;
  let last = 0; let m;
  while ((m = re.exec(html))) {
    pushText(html.slice(last, m.index));
    last = m.index + m[0].length;
    const closing = m[1] === '/'; const tag = m[2].toLowerCase();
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
      for (let i = stack.length - 1; i >= 1; i -= 1) if (stack[i].tag === tag) { stack.length = i; break; }
    }
  }
  pushText(html.slice(last));
  return container;
}

function brand() { return editorState.data?.brand || {}; }

/** 品牌名：新建时用表单草稿，已有菜单时用后端解析出的 brand / 菜单名。 */
function brandName() {
  const draft = editorState.creatingMenu ? editorState.brandDraft?.brand_name : null;
  return String(draft || brand().name || editorState.menuName || '品牌');
}

function channelLabel() { return editorState.channelTab === 'channel' ? '频道' : (editorState.channelTab === 'group' ? '群组' : 'Bot'); }

/** 主页 / 头像页显示的 @username（取绑定的 Bot 用户名，取不到用 bot）。 */
function profileUsername() {
  const menu = editorState.activeMenu?.menu || null;
  const raw = menu?.bot_username || menu?.username || editorState.activeMenu?.bound_bots?.[0] || '';
  return String(raw || 'bot').replace(/^@/, '');
}

/** 菜单按钮文案：后端解析的 menu_button_text 优先，其次按品牌字段展开，兜底「发现」。 */
function menuButtonText() {
  const fromData = editorState.data?.menu_button_text || editorState.data?.brand?.menu_button_text;
  if (fromData) return String(fromData);
  const tpl = editorState.creatingMenu
    ? (editorState.brandDraft?.menu_button || '')
    : (brand().menu_button || '');
  const name = brandName();
  const expanded = String(tpl || '').replace(/\{品牌\}|\{brand\}/g, name).trim();
  return expanded || `${name}发现`;
}

function localBody(page) {
  let text = expandBrandText(page.body_template || '');
  const dyn = new Set((editorState.catalog.variables || []).map((v) => v.key));
  return text.replace(/\{([^{}\n]{1,32})\}/g, (_, key) => dyn.has(key) ? `〔${key}〕` : `{${key}}`);
}

function mapPreviewButton(pageId, pb) {
  if (!pb || !pb.button_id) return null;
  return buttonsOfPage(pageId).find((b) => b.id === pb.button_id) || null;
}

function phoneButtonEl(button, opts = {}) {
  const selected = opts.selected != null ? Boolean(opts.selected) : editorState.selectedButtonId === button.id;
  const off = button.enabled === false;
  const btn = h('button', {
    type: 'button',
    class: `phone-kb-btn phone-kb-action${selected ? ' is-selected' : ''}${off ? ' is-off' : ''}${opts.draft ? ' is-draft' : ''}`,
    title: off ? '已隐藏（仍可编辑）' : '左键打开，长按拖动，右键配置',
    oncontextmenu: (ev) => {
      ev.preventDefault(); ev.stopPropagation();
      opts.select?.(button.id);
      opts.context?.(ev, button.id);
    },
    onclick: (ev) => {
      ev.preventDefault(); ev.stopPropagation();
      opts.select?.(button.id);
      opts.activate?.(button.id);
    },
  }, h('span', { class: 'kb-label', text: button.label || '未命名' }));
  if (off) btn.append(h('span', { class: 'kb-off-tag', text: '已隐藏' }));
  if (opts.reorder) {
    attachReorderGesture(btn, {
      key: button.id, pageKey: button.page_id, orientation: 'horizontal', holdMs: 420,
      onDrop: (src, dst, placement) => opts.reorder(src, dst, placement),
    });
  }
  return btn;
}

function renderKbFromDoc(kb, page, handlers, previewRows = null) {
  const list = buttonsOfPage(page.id);
  if (!list.length) return;
  const canUsePreview = previewRows && previewRows.length && !list.some((b) => b.enabled === false);
  const callbacks = {
    select: (id) => handlers.onSelectButton?.(id),
    context: (ev, id) => handlers.onPhoneButtonContext?.(ev, id),
    activate: (id) => handlers.onActivateButton?.(id),
    reorder: (src, dst, place) => handlers.onMoveButton?.(src, dst, place),
  };
  if (canUsePreview) {
    const highlightedVarIds = new Set();
    for (const row of previewRows) {
      const rowEl = h('div', { class: 'phone-kb-row' });
      for (const pb of row) {
        const b = mapPreviewButton(page.id, pb);
        if (b) {
          const isVarExpanded = Boolean(pb.region_key);
          let selectedOverride;
          if (isVarExpanded) {
            selectedOverride = editorState.selectedButtonId === b.id && !highlightedVarIds.has(b.id);
            if (selectedOverride) highlightedVarIds.add(b.id);
          }
          const previewDriven = Boolean(pb.preview_action || (pb.region_key && pb.preview_inputs));
          const el = phoneButtonEl(b, {
            ...callbacks,
            selected: selectedOverride,
            select: (id) => (previewDriven ? handlers.onFocusButton?.(id) : handlers.onSelectButton?.(id)),
            activate: () => {
              if (pb.preview_action) {
                handlers.onPreviewAction?.(pb.preview_action, {
                  pageId: page.id, regionKey: pb.region_key || null, inputs: pb.preview_inputs || {},
                });
              } else if (pb.region_key && pb.preview_inputs) {
                handlers.onPreviewContinuation?.(page.id, pb.region_key, pb.preview_inputs);
              } else {
                handlers.onActivateButton?.(b.id);
              }
            },
            context: (ev) => handlers.onPhoneButtonContext?.(ev, b.id),
            reorder: isVarExpanded ? null : callbacks.reorder,
          });
          el.querySelector('.kb-label').textContent = pb.text || b.label;
          rowEl.append(el);
        } else if (pb.preview_action || (pb.region_key && pb.preview_inputs)) {
          rowEl.append(h('button', {
            type: 'button', class: 'phone-kb-btn',
            text: pb.text || '按钮',
            onclick: (ev) => {
              ev.preventDefault(); ev.stopPropagation();
              if (pb.preview_action) {
                handlers.onPreviewAction?.(pb.preview_action, {
                  pageId: page.id, regionKey: pb.region_key || null, inputs: pb.preview_inputs || {},
                });
              } else {
                handlers.onPreviewContinuation?.(page.id, pb.region_key, pb.preview_inputs);
              }
            },
          }));
        } else {
          rowEl.append(h('button', { type: 'button', class: 'phone-kb-btn', disabled: true, text: pb.text || '按钮' }));
        }
      }
      if (rowEl.childNodes.length) kb.append(rowEl);
    }
    return;
  }
  let rowEl = null; let lastSlot = null;
  for (const b of list) {
    if (b.binding?.kind === 'variable') {
      if (rowEl) { kb.append(rowEl); rowEl = null; lastSlot = null; }
      const tplTitle = templateTitle(b.binding.variable_key, b.binding.template_key);
      const btn = phoneButtonEl(b, {
        ...callbacks,
        draft: false,
        activate: () => handlers.onSelectButton?.(b.id),
      });
      btn.classList.add('is-variable-group');
      btn.title = `变量模板：${tplTitle}`;
      kb.append(h('div', { class: 'phone-kb-row phone-kb-var-row' }, btn));
      continue;
    }
    if (!rowEl || lastSlot !== b.slot) {
      if (rowEl) kb.append(rowEl);
      rowEl = h('div', { class: 'phone-kb-row' });
      lastSlot = b.slot;
    }
    const cell = h('div', { class: 'phone-kb-cell' });
    cell.append(phoneButtonEl(b, { ...callbacks, draft: b.binding?.kind === 'unbound' }));
    rowEl.append(cell);
  }
  if (rowEl && rowEl.childNodes.length) kb.append(rowEl);
}

function readKeyboardOpen() {
  try { return localStorage.getItem('sousou.bot.keyboard_open') !== '0'; } catch { return true; }
}
function writeKeyboardOpen(open) {
  try { localStorage.setItem('sousou.bot.keyboard_open', open ? '1' : '0'); } catch { /* ignore */ }
}

function buildComposer(handlers) {
  let keyboardOpen = readKeyboardOpen();
  const rawPlaceholder = editorState.schema?.input_field_placeholder || '🔍 输入关键词搜索...';
  const placeholder = () => keyboardOpen ? rawPlaceholder : '输入消息...';
  const input = h('input', {
    type: 'text', class: 'phone-input', value: composerDraft, placeholder: placeholder(),
    'aria-label': '在预览手机中输入消息', autocomplete: 'off',
    oninput: (e) => { composerDraft = e.target.value; },
    onkeydown: (e) => {
      if (e.key === 'Enter' && !e.isComposing) {
        e.preventDefault();
        const raw = input.value.trim();
        if (!raw) return;
        composerDraft = ''; input.value = '';
        handlers.onSimulateInput?.(raw);
      }
    },
  });
  lastFocus = () => input.focus();
  const kbToggle = h('button', {
    type: 'button', class: `phone-compose-ico phone-kb-toggle${keyboardOpen ? ' is-open' : ''}`,
    title: keyboardOpen ? '收起键盘' : '展开键盘', 'aria-label': '切换键盘',
    onclick: () => { keyboardOpen = !keyboardOpen; writeKeyboardOpen(keyboardOpen); input.placeholder = placeholder(); kbToggle.textContent = keyboardOpen ? '⌨' : '⌨'; kbToggle.classList.toggle('is-open', keyboardOpen); },
  }, '⌨');
  const attach = h('button', {
    type: 'button', class: 'phone-compose-ico', title: '附件', 'aria-label': '附件',
    onclick: () => toast('附件按钮由 Telegram 客户端提供，不属于菜单编排'),
  }, '📎');
  const menuText = menuButtonText();
  const menuChip = h('button', {
    type: 'button', class: 'phone-bot-chip', text: menuText, title: 'Telegram 左下角菜单按钮（客户端原生）',
    onclick: () => handlers.onOpenMenuButton?.(),
  });
  return h('div', { class: 'phone-compose' }, menuChip, attach, input, kbToggle);
}

function renderDesktopScreen(handlers) {
  const screen = h('div', { class: 'phone-screen phone-desktop' });
  screen.append(
    h('div', { class: 'phone-desktop-wall' }),
    h('div', { class: 'phone-desktop-status' },
      h('span', { class: 'phone-desktop-time', text: '9:41' }),
      h('span', { class: 'phone-desktop-dots', text: '•••' })),
    h('button', {
      type: 'button', class: 'phone-desktop-icon', title: '打开应用：选择或新建一个品牌',
      'aria-label': '打开 Telegram',
      onclick: () => handlers.onOpenProfile?.(),
    }, h('span', { class: 'phone-desktop-icon-glyph', text: '🚀' })),
    h('div', { class: 'phone-desktop-hint', text: '先在左上角选择或新建一个品牌' }),
  );
  return screen;
}

function renderProfileScreen(handlers) {
  const draft = editorState.creatingMenu ? (editorState.brandDraft || {}) : {};
  const name = brandName();
  const channel = editorState.creatingMenu
    ? (draft.official_channel || '')
    : String(editorState.data?.brand?.official_channel || '');
  const desc = editorState.brandPreview || '简介 / 描述由平台资料模板统一下发（按当前品牌展开）。';
  const channel_ = editorState.channelTab || 'bot';
  const screen = h('div', { class: `phone-screen phone-profile phone-theme-${channel_}` });
  screen.append(
    h('div', { class: 'phone-profile-top' },
      h('button', {
        type: 'button', class: 'phone-back phone-profile-back', text: '‹', title: '返回聊天页',
        onclick: () => handlers.onBackToChat?.(),
      }),
      h('span', { class: 'phone-profile-top-title', text: editorState.creatingMenu ? '新建品牌' : '主页' })),
    h('div', { class: 'phone-profile-scroll' },
      h('div', { class: 'phone-profile-avatar', text: String(name).trim().slice(0, 1) || 'B' }),
      h('div', { class: 'phone-profile-name', text: name }),
      h('div', { class: 'phone-profile-username', text: `@${profileUsername()}` }),
      channel ? h('div', { class: 'phone-profile-channel', text: channel }) : null,
      h('div', { class: 'phone-profile-desc', text: desc }),
      h('div', { class: 'phone-profile-actions' },
        h('button', {
          type: 'button', class: 'phone-profile-open-app', text: menuButtonText(),
          title: 'Telegram 左下角菜单按钮（由品牌配置决定）',
          onclick: () => handlers.onOpenMenuButton?.(),
        })),
    ),
  );
  return screen;
}

function renderChatScreen(handlers) {
  const channel = editorState.channelTab || 'bot';
  const screen = h('div', { class: `phone-screen phone-theme-${channel}` });
  const chat = h('div', { class: 'phone-chat' });
  const command = editorState.command || commandsForChannel(channel)[0]?.command || '';

  // chat 屏不提供「返回主屏」按钮；点头像 / 标题进入主页（profile）
  const head = h('div', { class: 'phone-chat-head' },
    h('button', {
      type: 'button', class: 'phone-avatar', text: brandName().trim().slice(0, 1) || 'B',
      title: `${brandName()} · 查看主页`,
      onclick: () => handlers.onOpenProfile?.(),
    }),
    h('button', {
      type: 'button', class: 'phone-chat-title',
      title: '查看主页 / 品牌信息',
      onclick: () => handlers.onOpenProfile?.(),
    },
      h('b', { text: brandName() }),
      h('span', { text: `${channelLabel()} · ${String(command || '').startsWith('/') ? command : `/${command || ''}`}` })),
    h('button', { type: 'button', class: 'phone-head-ico phone-head-btn', text: '⌕', title: '搜索', onclick: () => lastFocus?.() }),
    h('button', { type: 'button', class: 'phone-head-ico phone-head-btn', text: '⋮', title: '更多' }));
  screen.append(head);

  if (command) {
    const bubble = h('div', {
      class: 'phone-out-row',
      oncontextmenu: (ev) => handlers.onCommandContextMenu?.(ev, command),
    }, h('div', { class: 'phone-out-bubble', 'data-command': command, title: '右键引用回复' },
      h('span', { text: `/${command}` }), h('small', { text: '✓✓' })));
    chat.append(bubble);
  }

  const sim = editorState.searchPreview?.page ? editorState.searchPreview : null;
  if (sim) {
    const simCard = h('div', { class: 'phone-bot-card phone-sim-card' });
    simCard.append(h('div', { class: 'phone-quote' },
      h('div', { class: 'phone-quote-name', text: '你对 Bot 说' }),
      h('div', { class: 'phone-quote-text', text: sim.text })));
    const textEl = h('div', { class: 'phone-text' });
    renderTelegramHtml(textEl, sim.page.text || '');
    simCard.append(h('div', { class: 'phone-text-area' }, textEl));
    const simKb = h('div', { class: 'phone-kb' });
    for (const row of sim.page.rows || []) {
      const rowEl = h('div', { class: 'phone-kb-row' });
      for (const b of row) {
        rowEl.append(h('button', {
          type: 'button', class: 'phone-kb-btn phone-sim-btn', text: b.text || '按钮',
          title: '搜索结果预览按钮', onclick: () => toast('搜索结果按钮由线上 Bot 实际执行。'),
        }));
      }
      if (rowEl.childNodes.length) simKb.append(rowEl);
    }
    simCard.append(simKb);
    chat.append(simCard);
  }

  const pageId = editorState.currentPageId || null;
  const pageRaw = pageId ? pageById(pageId) : null;
  const page = pageRaw ? { id: pageId, ...pageRaw } : null;
  if (page && !sim) {
    const card = h('div', { class: 'phone-bot-card' });
    card.append(h('div', { class: 'phone-quote' },
      h('div', { class: 'phone-quote-name', text: '你对 Bot 说' }),
      h('div', { class: 'phone-quote-text', text: `/${command}` })));
    const textEl = h('div', { class: 'phone-text' });
    const pv = editorState.preview && editorState.previewForPageId === pageId ? editorState.preview : null;
    const text = pv?.text || localBody(page);
    if (text) renderTelegramHtml(textEl, text);
    else textEl.append(h('span', { class: 'phone-empty-text', text: '（空白消息）' }));
    card.append(h('div', { class: 'phone-text-area' }, textEl));
    const kb = h('div', { class: 'phone-kb' });
    renderKbFromDoc(kb, page, handlers, pv && editorState.previewForPageId === pageId ? pv.rows : null);
    card.append(kb);
    card.addEventListener('contextmenu', (ev) => {
      if (ev.target.closest('.phone-kb-btn')) return;
      ev.preventDefault(); ev.stopPropagation();
      handlers.onContextMenu?.(ev, null);
    });
    card.addEventListener('click', (ev) => {
      if (ev.target.closest('.phone-kb-btn')) return;
      handlers.onSelectPage?.(pageId);
    });
    chat.append(card);
  }
  screen.append(chat);
  screen.append(buildComposer(handlers));
  return screen;
}

/**
 * 手机预览：五屏状态机 = phoneScreen(desktop | profile | chat) × channelTab(bot | channel | group)。
 * 频道 / 群组页复用 chat 屏，只换 phone-theme-* 主题色。
 */
export function renderPhone(rootEl, handlers = {}) {
  rootEl.replaceChildren();
  const current = editorState.phoneScreen || 'desktop';
  const hasMenu = Boolean(editorState.menuId) || Boolean(editorState.creatingMenu);
  // 未选择菜单时永远停在桌面屏
  const screenName = hasMenu ? current : 'desktop';
  let screen;
  if (screenName === 'desktop') screen = renderDesktopScreen(handlers);
  else if (screenName === 'profile') screen = renderProfileScreen(handlers);
  else screen = renderChatScreen(handlers);
  rootEl.append(h('div', { class: 'phone-shell' }, screen));
  return rootEl;
}
