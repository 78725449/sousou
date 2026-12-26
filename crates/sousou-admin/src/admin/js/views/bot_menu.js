import { h, safeUrl, toast } from '../core.js';
import {
  editorState, loadBotMenu, selectBot, emptyDoc, markChanged, refreshPreview,
  publishMenu, rollbackMenu, flushPendingSave, setChannel, navigateToPage, selectCommandPage, selectButton, deriveView,
  commandsForChannel, commandPageId, pageById, buttonsOfPage,
  buttonById, labelOfButton, bindingPrefix, branchIsOpen, setBranchPath, createReplyPageForCommand,
  createButton, createVariableButton, duplicateButton, removeButton, toggleHidden, moveButton,
  previewAction, previewContinuation, simulateSearch,
} from './menu_editor/state.js';
import { renderPhone } from './menu_editor/phone.js';
import { showCommandMenu, showPageCreateMenu, showButtonMenu, closeContextMenu } from './menu_editor/context.js';
import { renderInspector, renderButtonStrip } from './menu_editor/inspector.js';
import { expandBrandText } from './menu_editor/token_editor.js';
import { attachReorderGesture } from './menu_editor/drag.js';

function openHistoryModal(onDone) {
  const modal = h('div', { class: 'menu-modal-backdrop' });
  const box = h('div', { class: 'menu-modal' });
  const close = () => modal.remove();
  box.append(
    h('div', { class: 'menu-modal-head' }, h('b', { text: '历史版本' }),
      h('button', { type: 'button', class: 'btn btn-sm', text: '关闭', onclick: close })),
  );
  const list = h('div', { class: 'menu-rev-list' });
  if (!editorState.revisions.length) list.append(h('div', { class: 'menu-empty', text: '还没有发布过版本。' }));
  for (const rev of editorState.revisions) {
    const current = Number(rev.version_no) === Number(editorState.publishedRevision);
    list.append(h('div', { class: 'menu-rev-item' },
      h('div', {}, h('b', { text: `v${rev.version_no}${current ? '（当前线上）' : ''}` }),
        h('span', { text: `${rev.note || '未填写说明'} · ${String(rev.published_at || rev.created_at || '').replace('T', ' ').slice(0, 16)}` })),
      h('button', { type: 'button', class: 'btn btn-sm', text: '回滚到这一版', disabled: current, onclick: async () => {
        if (!confirm(`确认回滚到 v${rev.version_no}？当前线上菜单会被替换，历史记录会保留。`)) return;
        try { await rollbackMenu(rev.version_no, `回滚到 v${rev.version_no}`); close(); toast(`已回滚到 v${rev.version_no}`); await onDone?.(); }
        catch (e) { toast(`回滚失败：${e?.message || e}`, 'error'); }
      } }),
    ));
  }
  box.append(list); modal.append(box);
  modal.addEventListener('mousedown', (e) => { if (e.target === modal) close(); });
  document.body.append(modal);
}

async function openPublishDialog(onDone) {
  await flushPendingSave().catch(() => {});
  const lint = editorState.lint || { errors: [] };
  const modal = h('div', { class: 'menu-modal-backdrop' });
  const box = h('div', { class: 'menu-modal' });
  const close = () => modal.remove();
  const note = h('input', { class: 'input', type: 'text', placeholder: '这次发布改了什么？（可选）' });
  const errors = lint.errors || [];
  const issues = errors.length ? h('div', { class: 'menu-issue-list' }) : null;
  if (issues) for (const e of errors) issues.append(h('div', { class: 'menu-issue', text: `需要修正：${e.message}` }));
  const publishBtn = h('button', {
    type: 'button', class: 'btn btn-primary', text: '确认发布', disabled: errors.length > 0,
    onclick: async () => {
      try { const res = await publishMenu(note.value.trim()); close(); toast(`已发布 v${res.revision.version_no}`); await onDone?.(); }
      catch (e) { toast(`发布失败：${e?.message || e}`, 'error'); }
    },
  });
  box.append(
    h('div', { class: 'menu-modal-head' }, h('b', { text: '发布菜单' }),
      h('button', { type: 'button', class: 'btn btn-sm', text: '取消', onclick: close })),
    h('div', { class: 'menu-notice', text: `发布后立即生效，将影响 @${editorState.bot} 及 ${editorState.followersCount} 个跟随它的克隆 BOT。` }),
    h('label', { class: 'menu-field' }, h('span', { class: 'menu-field-label', text: '发布说明' }), note),
  );
  if (issues) box.append(issues);
  box.append(h('div', { class: 'menu-modal-actions' }, publishBtn));
  modal.append(box);
  modal.addEventListener('mousedown', (e) => { if (e.target === modal) close(); });
  document.body.append(modal);
}

export async function renderBots() {
  const pageRoot = h('div', { class: 'menu-editor-page' });
  try { await loadBotMenu(); }
  catch (e) { pageRoot.append(h('div', { class: 'menu-empty', text: `加载菜单编排失败：${e?.message || e}` })); return { body: pageRoot, actions: [] }; }

  const top = h('div', { class: 'menu-editor-top' });
  const workspace = h('div', { class: 'menu-workspace' });
  const outline = h('aside', { class: 'menu-outline' });
  const phoneMount = h('div', { class: 'phone-mount' });
  const phoneStage = h('div', { class: 'phone-stage' }, phoneMount);
  const inspector = h('aside', { class: 'bot-inspector' });
  const designer = h('div', { class: 'bot-designer' }, phoneStage, inspector);
  workspace.append(outline, designer);
  pageRoot.append(top, workspace);

  function updateTopStatus() {
    const save = editorState.saving ? '保存中…' : (editorState.hasMenu ? '已自动保存' : '尚未保存');
    document.querySelectorAll('[data-save-status]').forEach((el) => { el.textContent = save; });
    const pub = top.querySelector('[data-publish-btn]');
    if (pub) pub.disabled = !editorState.hasMenu;
  }

  function renderTop() {
    top.replaceChildren();
    const botSelect = h('select', { class: 'input menu-top-select', 'aria-label': '选择 BOT', onchange: async (e) => {
      await selectBot(e.target.value);
      editorState.expandedPaths = {};
      renderAll();
      refreshPreview();
    } });
    for (const b of editorState.systemBots) {
      const o = h('option', { value: b.username, text: b.title || `@${b.username}` });
      if (b.username === editorState.bot) o.selected = true;
      botSelect.append(o);
    }
    const status = editorState.publishedRevision
      ? h('span', { class: 'menu-publish-state is-published', text: `已发布 v${editorState.publishedRevision}` })
      : h('span', { class: 'menu-publish-state', text: '尚未发布' });
    const saveStatus = h('span', { class: 'menu-autosave', 'data-save-status': '1', text: editorState.saving ? '保存中…' : (editorState.hasMenu ? '已自动保存' : '尚未保存') });
    const historyBtn = h('button', { type: 'button', class: 'btn', text: '历史版本', onclick: () => openHistoryModal(async () => { await loadBotMenu(editorState.bot); renderAll(); refreshPreview(); }) });
    const publishBtn = h('button', { type: 'button', class: 'btn btn-primary', 'data-publish-btn': '1', text: '发布', disabled: !editorState.hasMenu, onclick: () => openPublishDialog(async () => { await loadBotMenu(editorState.bot); renderAll(); refreshPreview(); }) });
    const previewModeSel = h('select', { class: 'input menu-top-select', title: '预览版本', onchange: (e) => { editorState.previewMode = e.target.value || 'draft'; refreshPreview(); renderPhonePane(); } },
      h('option', { value: 'draft', text: '草稿' }), h('option', { value: 'published', text: '已发布' }));
    previewModeSel.value = editorState.previewMode || 'draft';
    const identitySel = h('select', { class: 'input menu-top-select', title: '预览身份', onchange: (e) => {
      const [uid, name] = e.target.value.split('|');
      editorState.previewUid = Number(uid) || 0; editorState.previewName = name || '普通用户';
      refreshPreview(); renderPhonePane();
    } }, h('option', { value: '0|普通用户', text: '普通用户' }), h('option', { value: '1|测试用户', text: '测试用户' }));
    identitySel.value = `${editorState.previewUid}|${editorState.previewName}`;
    top.append(
      h('div', { class: 'menu-top-group' }, h('span', { class: 'menu-top-label', text: 'BOT' }), botSelect),
      h('div', { class: 'menu-top-group' }, status, saveStatus),
      h('div', { class: 'menu-top-group' }, h('span', { class: 'menu-top-label', text: '预览' }), previewModeSel, identitySel),
      h('div', { class: 'menu-top-group', style: { marginLeft: 'auto' } }, historyBtn, publishBtn),
    );
  }

  function treeRow(opts) {
    const caretBtn = h('button', {
      type: 'button', class: 'menu-tree-caret', 'aria-label': opts.caret ? (opts.caret.title || '展开') : '无子级',
      text: opts.caret ? opts.caret.text : '', disabled: !opts.caret, tabindex: '-1',
      onclick: (ev) => { ev.preventDefault(); ev.stopPropagation(); opts.caret?.onClick?.(); },
      oncontextmenu: (ev) => { ev.preventDefault(); ev.stopPropagation(); },
    });
    const row = h('div', {
      class: `menu-tree-row${opts.active ? ' is-active' : ''}`, role: 'treeitem', tabindex: '0',
      'aria-expanded': opts.caret ? String(Boolean(opts.expanded)) : null,
      onclick: () => opts.onClick?.(),
      onkeydown: (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); opts.onClick?.(); } },
      oncontextmenu: (ev) => { ev.preventDefault(); ev.stopPropagation(); opts.onContextMenu?.(ev); },
    }, caretBtn, h('span', { class: 'menu-tree-label', text: opts.text }));
    if (opts.desc) row.append(h('span', { class: 'menu-tree-desc', text: opts.desc }));
    if (opts.tag) row.append(h('span', { class: 'menu-tree-tag', text: opts.tag }));
    return row;
  }

  function renderPageContents(pageId, path, handlers, depth, commandKey, ancestorBranches) {
    const page = pageById(pageId);
    if (!page) return null;
    const view = deriveView();
    const branch = h('div', { class: 'menu-tree-branch', 'data-depth': depth });
    branch.append(treeRow({
      text: '📄正文',
      active: view.currentPageId === pageId && !view.selectedButtonId,
      onClick: () => handlers.onSelectPage(pageId),
      onContextMenu: (ev) => handlers.onTreePageContext(ev, pageId),
    }));
    for (const b of buttonsOfPage(pageId)) {
      const prefix = bindingPrefix(b.binding);
      const title = `${prefix}${labelOfButton(b)}`;
      const isPage = b.binding?.kind === 'page';
      const targetId = isPage ? b.binding.page_id : null;
      const targetExists = targetId && pageById(targetId);
      const inPath = targetId && path.includes(targetId);
      const branchKey = `btn:${b.id}@${path.join('/')}`;
      const branchPath = [...ancestorBranches, branchKey];
      const open = Boolean(targetExists) && !inPath && branchIsOpen(branchKey);
      const row = treeRow({
        text: title,
        active: view.selectedButtonId === b.id,
        tag: b.enabled === false ? '隐藏' : '',
        caret: targetExists && !inPath ? {
          text: open ? '▾' : '▸', title: open ? '收起' : '展开',
          onClick: () => { setBranchPath(commandKey, branchPath, !open); renderAll(); },
        } : null,
        expanded: open,
        onClick: () => handlers.onSelectTreeButton(b.id, { open: isPage }),
        onContextMenu: (ev) => handlers.onTreeButtonContext(ev, b.id),
      });
      attachReorderGesture(row, { key: b.id, pageKey: b.page_id, orientation: 'vertical', ignoreSelector: '.menu-tree-caret', onDrop: (src, dst, placement) => handlers.onMoveButton?.(src, dst, placement) });
      branch.append(row);
      if (open) {
        const child = renderPageContents(targetId, [...path, targetId], handlers, depth + 1, commandKey, branchPath);
        if (child) {
          const wrap = h('div', { class: 'menu-tree-children' }, child);
          branch.append(wrap);
        }
      }
    }
    return branch;
  }

  function renderOutline() {
    closeContextMenu();
    outline.replaceChildren();
    const tabs = h('div', { class: 'menu-channel-tabs', role: 'tablist' });
    for (const [key, label] of [['bot', 'BOT'], ['channel', '频道'], ['group', '群组']]) {
      tabs.append(h('button', {
        type: 'button', class: `menu-channel-tab${editorState.channelTab === key ? ' is-active' : ''}`, role: 'tab',
        'aria-selected': String(editorState.channelTab === key), text: label,
        onclick: () => { setChannel(key); renderAll(); refreshPreview(); },
      }));
    }
    outline.append(tabs);
    const list = h('div', { class: 'menu-tree', role: 'tree', 'aria-label': '命令与页面树' });
    const view = deriveView();
    const commands = commandsForChannel(editorState.channelTab);
    if (!commands.length) list.append(h('div', { class: 'menu-empty', text: '当前渠道没有菜单命令。' }));
    for (const cmd of commands) {
      const pageId = cmd.target?.kind === 'page' ? cmd.target.page_id : null;
      const page = pageId ? pageById(pageId) : null;
      const branchKey = `cmd:${editorState.channelTab}:${cmd.command}`;
      const open = Boolean(page) && branchIsOpen(branchKey);
      const desc = expandBrandText(cmd.title || '').replace(/\s+/g, ' ').trim();
      list.append(treeRow({
        text: `/${cmd.command}`, desc,
        active: editorState.command === cmd.command && !view.selectedButtonId && (view.currentPageId === pageId || !view.currentPageId),
        caret: page ? { text: open ? '▾' : '▸', title: open ? '收起命令树' : '展开命令树', onClick: () => { setBranchPath(branchKey, [branchKey], !open); renderAll(); } } : null,
        expanded: open,
        onClick: () => handlers.onSelectCommand(cmd.command),
      }));
      if (open) {
        const branch = renderPageContents(pageId, [pageId], handlers, 1, branchKey, [branchKey]);
        if (branch) list.append(h('div', { class: 'menu-tree-children' }, branch));
      }
    }
    outline.append(list);
    requestAnimationFrame(() => {
      const active = outline.querySelector('.menu-tree-row.is-active');
      active?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
    });
  }

  function renderPhonePane() {
    const oldChat = phoneMount.querySelector('.phone-chat');
    const scrollTop = oldChat ? oldChat.scrollTop : 0;
    renderPhone(phoneMount, handlers);
    const newChat = phoneMount.querySelector('.phone-chat');
    if (newChat) newChat.scrollTop = scrollTop;
    requestAnimationFrame(() => {
      const selected = phoneMount.querySelector('.phone-kb-btn.is-selected');
      selected?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
    });
  }

  function renderInspectorPane() {
    inspector.replaceChildren();
    if (!editorState.doc) {
      inspector.append(h('div', { class: 'bot-inspector-card empty-inspector' },
        h('div', { class: 'empty-inspector-title', text: '尚未创建菜单' }),
        h('button', { type: 'button', class: 'btn btn-primary', text: '新建空白画布', onclick: () => {
          editorState.doc = emptyDoc(); editorState.hasMenu = true;
          editorState.currentPageId = null; editorState.selectedButtonId = null; editorState.expandedPaths = {};
          markChanged(); renderAll();
        } })));
      return;
    }
    renderInspector(inspector, handlers);
  }

  function renderAll() {
    renderTop();
    renderOutline();
    renderPhonePane();
    renderInspectorPane();
    editorState.onPreview = () => { renderPhonePane(); };
    updateTopStatus();
  }

  async function refreshAndRender() {
    renderAll();
    await refreshPreview();
  }

  // Single render scheduler: event handlers submit the parts that changed and one
  // microtask flushes them in a fixed order instead of hand-chaining rerenderXxx.
  const pendingRender = new Set();
  let renderScheduled = false;
  function scheduleRender(parts = {}) {
    for (const [key, value] of Object.entries(parts)) if (value) pendingRender.add(key);
    if (renderScheduled) return;
    renderScheduled = true;
    queueMicrotask(() => {
      renderScheduled = false;
      const pending = new Set(pendingRender);
      pendingRender.clear();
      if (pending.has('top')) renderTop();
      if (pending.has('outline')) renderOutline();
      if (pending.has('phone')) renderPhonePane();
      if (pending.has('inspector')) renderInspectorPane();
      else if (pending.has('strip')) {
        const strip = inspector.querySelector('.menu-button-strip-wrap');
        if (strip) renderButtonStrip(strip, handlers);
      }
      updateTopStatus();
    });
  }

  const handlers = {
    rerenderAll: () => renderAll(),
    rerender: (parts) => scheduleRender(parts),
    onRevealPage: async (pageId) => { navigateToPage(pageId); renderAll(); await refreshPreview(); },
    onSelectCommand: async (command) => {
      selectCommandPage(command, { channel: editorState.channelTab, expand: false });
      renderAll();
      await refreshPreview();
    },
    onSelectPage: async (pageId) => {
      navigateToPage(pageId);
      renderAll();
      await refreshPreview();
    },
    onSelectTreeButton: async (buttonId, opts = {}) => {
      const b = buttonById(buttonId);
      if (opts.open && b?.binding?.kind === 'page' && pageById(b.binding.page_id)) {
        navigateToPage(b.binding.page_id);
      } else {
        selectButton(buttonId);
      }
      renderAll();
      await refreshPreview();
    },
    onFocusButton: (buttonId) => {
      selectButton(buttonId);
      renderAll();
    },
    onSelectButton: async (buttonId) => {
      selectButton(buttonId);
      renderAll();
      await refreshPreview();
    },
    onActivateButton: async (buttonId) => {
      const b = buttonById(buttonId);
      if (!b) return;
      if (b.binding?.kind === 'page' && pageById(b.binding.page_id)) {
        navigateToPage(b.binding.page_id);
        renderAll();
        await refreshPreview();
        return;
      }
      selectButton(buttonId);
      if (b.binding?.kind === 'action') {
        const out = await previewAction(b.binding.action_id, { pageId: b.page_id });
        if (out.kind === 'page') {
          if (out.toast) toast(out.toast);
        } else if (out.kind === 'toast') toast(out.text || '动作已完成预览。');
        else if (out.kind === 'prompt') toast(`将提示用户：${out.text || ''}`);
        else if (out.kind === 'refresh') toast(out.text || '将刷新当前页。');
        else if (out.kind === 'none') toast(out.text || '该动作运行时将直接响应或提示用户输入。');
        renderAll();
        return;
      }
      if (b.binding?.kind === 'url') {
        const u = safeUrl(b.binding.url);
        if (u) window.open(u, '_blank', 'noopener,noreferrer'); else toast('链接无效');
        renderAll();
        return;
      }
      renderAll();
    },
    onPreviewAction: async (actionId, opts = {}) => {
      const out = await previewAction(actionId, opts);
      if (out.kind === 'toast') toast(out.text || '动作已完成预览。');
      else if (out.kind === 'prompt') toast(`将提示用户：${out.text || ''}`);
      else if (out.kind === 'refresh') toast(out.text || '已刷新当前页面预览。');
      else if (out.kind === 'none') toast(out.text || '该动作在预览中不返回页面。');
      else if (out.kind === 'page' && out.toast) toast(out.toast);
      renderPhonePane();
    },
    onPreviewContinuation: async (pageId, regionKey, inputs) => {
      const page = await previewContinuation(regionKey, inputs);
      if (!page) toast('结果区刷新预览不可用。', 'error');
      renderPhonePane();
    },
    onSimulateInput: async (raw) => {
      if (raw.startsWith('/')) {
        const name = raw.slice(1).trim().split(/\s+/)[0].toLowerCase();
        for (const channel of ['bot', 'channel', 'group']) {
          const cmd = commandsForChannel(channel).find((c) => c.command === name);
          if (cmd) {
            selectCommandPage(name, { channel, expand: true });
            renderAll(); await refreshPreview(); return;
          }
        }
        toast(`未识别的命令 /${name}`); return;
      }
      const out = await simulateSearch(raw);
      if (out.page) { renderPhonePane(); return; }
      toast(out.error ? `搜索预览失败：${out.error}` : '没有可预览的搜索结果。', 'error');
    },
    onPhoneBack: async () => {
      const pageId = commandPageId(editorState.command);
      if (pageId) { navigateToPage(pageId, { command: editorState.command, switchCommand: false }); renderAll(); await refreshPreview(); }
    },
    onOpenMenuButton: () => toast('Telegram 客户端左下角菜单按钮由平台配置。'),
    onCommandContextMenu: (ev, command) => showCommandMenu(ev, command, handlers),
    onQuoteReply: async (command) => {
      createReplyPageForCommand(command);
      renderAll();
      await refreshPreview();
    },
    onContextMenu: (ev, buttonId) => {
      if (buttonId) return handlers.onPhoneButtonContext(ev, buttonId);
      const pageId = editorState.currentPageId;
      if (pageId && pageById(pageId)) showPageCreateMenu(ev, pageId, null, handlers);
    },
    onPhoneButtonContext: (ev, buttonId) => {
      selectButton(buttonId);
      renderAll();
      showButtonMenu(ev, buttonId, handlers);
    },
    onTreeButtonContext: (ev, buttonId) => {
      selectButton(buttonId);
      renderAll();
      showButtonMenu(ev, buttonId, handlers);
    },
    onTreePageContext: (ev, pageId) => {
      navigateToPage(pageId); renderAll();
      showPageCreateMenu(ev, pageId, null, handlers);
    },
    onCreateButton: async (pageId, anchorId) => {
      const b = createButton(pageId, anchorId);
      renderAll();
      if (b) await refreshPreview();
    },
    onCreateVariableButton: async (pageId, key, templateKey, anchorId) => {
      createVariableButton(pageId, key, templateKey, anchorId);
      renderAll();
      await refreshPreview();
    },
    onDuplicateButton: async (buttonId) => { duplicateButton(buttonId); renderAll(); await refreshPreview(); },
    onDeleteButton: async (buttonId) => { removeButton(buttonId); renderAll(); await refreshPreview(); },
    onToggleHidden: async (buttonId) => { toggleHidden(buttonId); renderAll(); await refreshPreview(); },
    onMoveButton: async (src, dst, placement) => { moveButton(src, dst, placement); renderAll(); await refreshPreview(); },
  };

  renderAll();
  refreshPreview();
  return { body: pageRoot, actions: [] };
}
