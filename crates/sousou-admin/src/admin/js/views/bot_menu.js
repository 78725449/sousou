import { h, api, safeUrl, toast, formDialog } from '../core.js';
import {
  editorState, loadBotMenu, selectBot, newBlankDoc, ensureDoc, ensureDocShape, ensurePage,
  nodeByKey, hasChildren, childrenOf, nodeDepth, nodeAction, addNode, removeNode, duplicateNode,
  convertToContainer, assignAction, clearNodeAction, genActionRefFromChoice, internalPageKey,
  markChanged, saveNow, refreshPreview, publishMenu, rollbackMenu, applyAutoFix, scheduleSave,
  pathTrail, nodeKeyOfPage, randomKey,
} from './menu_editor/state.js';
import { renderPhone } from './menu_editor/phone.js';
import { showContextMenu, closeContextMenu } from './menu_editor/context.js';
import { renderInspector } from './menu_editor/inspector.js';
import { refreshTokenEditors } from './menu_editor/token_editor.js';



function openHistoryModal(onDone) {
  const modal = h('div', { class: 'menu-modal-backdrop' });
  const box = h('div', { class: 'menu-modal' });
  const close = () => modal.remove();
  const head = h('div', { class: 'menu-modal-head' },
    h('b', { text: '历史版本' }),
    h('button', { type: 'button', class: 'btn btn-sm', text: '关闭', onclick: close }));
  const list = h('div', { class: 'menu-rev-list' });
  if (!editorState.revisions.length) list.append(h('div', { class: 'menu-empty', text: '还没有发布过版本。' }));
  for (const rev of editorState.revisions) {
    const isCurrent = Number(rev.version_no) === Number(editorState.publishedRevision);
    const item = h('div', { class: 'menu-rev-item' },
      h('div', {},
        h('b', { text: `v${rev.version_no}${isCurrent ? '（当前线上）' : ''}` }),
        h('span', { text: `${rev.note || '未填写说明'} · ${String(rev.published_at || rev.created_at || '').replace('T', ' ').slice(0, 16)}` })),
      h('button', { type: 'button', class: 'btn btn-sm', text: '回滚到这一版', disabled: isCurrent, onclick: async () => {
        if (!confirm(`确认回滚到 v${rev.version_no}？当前线上菜单会被替换，历史记录会保留。`)) return;
        try {
          await rollbackMenu(rev.version_no, `回滚到 v${rev.version_no}`);
          close(); toast(`已回滚到 v${rev.version_no}`); await onDone?.();
        } catch (e) { toast(`回滚失败：${e?.message || e}`, 'error'); }
      } }));
    list.append(item);
  }
  box.append(head, list);
  modal.append(box);
  modal.addEventListener('mousedown', (e) => { if (e.target === modal) close(); });
  document.body.append(modal);
}

async function openPublishDialog(onDone) {
  await saveNow().catch(() => {});
  const lint = editorState.lint || { errors: [], warnings: [] };
  const modal = h('div', { class: 'menu-modal-backdrop' });
  const box = h('div', { class: 'menu-modal' });
  const close = () => modal.remove();
  const note = h('input', { class: 'input', type: 'text', placeholder: '这次发布改了什么？（可选）' });
  const issues = h('div', { class: 'menu-issue-list' });
  for (const e of lint.errors || []) issues.append(h('div', { class: 'menu-issue', text: `需要修正：${e.message}` }));
  for (const w of lint.warnings || []) issues.append(h('div', { class: 'menu-issue warn', text: `提醒：${w.message}` }));
  if (!lint.errors?.length && !lint.warnings?.length) issues.append(h('div', { class: 'menu-summary-line', text: '检查通过，没有发现问题。' }));
  const publishBtn = h('button', {
    type: 'button', class: 'btn btn-primary', text: '确认发布',
    disabled: Boolean(lint.errors?.length),
    onclick: async () => {
      try {
        const res = await publishMenu(note.value.trim());
        close();
        toast(`已发布 v${res.revision.version_no}`);
        await onDone?.();
      } catch (e) {
        toast(`发布失败：${e?.message || e}`, 'error');
      }
    },
  });
  box.append(
    h('div', { class: 'menu-modal-head' }, h('b', { text: '发布菜单' }), h('button', { type: 'button', class: 'btn btn-sm', text: '取消', onclick: close })),
    h('div', { class: 'menu-notice', text: `发布后立即生效，将影响 @${editorState.bot} 及 ${editorState.followersCount} 个跟随它的克隆 BOT。` }),
    h('label', { class: 'menu-field' }, h('span', { class: 'menu-field-label', text: '发布说明' }), note),
    issues,
    h('div', { class: 'menu-inspector-actions' }, publishBtn));
  modal.append(box);
  modal.addEventListener('mousedown', (e) => { if (e.target === modal) close(); });
  document.body.append(modal);
}

export async function renderBots() {
  const pageRoot = h('div', { class: 'menu-editor-page' });
  let loading = true;
  try {
    await loadBotMenu();
  } catch (e) {
    pageRoot.append(h('div', { class: 'menu-empty', text: `加载菜单编排失败：${e?.message || e}` }));
    return { body: pageRoot, actions: [] };
  }
  loading = false;

  const top = h('div', { class: 'menu-editor-top' });
  const workspace = h('div', { class: 'menu-workspace' });
  const outline = h('aside', { class: 'menu-outline' });
  const phoneStage = h('section', { class: 'phone-stage' });
  let lintBar = null;
  let outlineSelectedKey = null;
  const phoneRoot = h('div', { class: 'phone-mount' });
  const inspector = h('aside', { class: 'bot-inspector' });
  const designer = h('div', { class: 'bot-designer' }, phoneStage, inspector);
  phoneStage.append(phoneRoot);
  workspace.append(outline, designer);
  pageRoot.append(h('div', { class: 'menu-editor' }, top, workspace));

  function renderPhonePane() {
    if (!editorState.doc) return;
    phoneRoot.replaceChildren();
    renderPhone(phoneRoot, handlers);
  }

  function commitNow() {
    markChanged();
    if (editorState.saveTimer) { clearTimeout(editorState.saveTimer); editorState.saveTimer = null; }
    renderAll();
    saveNow().catch(() => {});
  }

  function liveSnapshot(entry) {
    const { stack, ...rest } = entry;
    return rest;
  }

  function pushLive(entry) {
    const stack = editorState.livePreview ? [...(editorState.livePreview.stack || []), liveSnapshot(editorState.livePreview)] : [];
    editorState.livePreview = { ...entry, stack };
    renderPhonePane();
  }

  function popLive() {
    const live = editorState.livePreview;
    if (!live) return;
    const stack = Array.isArray(live.stack) ? live.stack.slice() : [];
    const prev = stack.pop();
    editorState.livePreview = prev ? { ...prev, stack } : null;
    renderPhonePane();
  }

  function exitLive() {
    if (!editorState.livePreview) return;
    editorState.livePreview = null;
    renderPhonePane();
  }

  async function openLiveCapability(capability, args = '', label = '') {
    if (!capability) return;
    if (capability === 'nav.start' || capability === 'nav.home') {
      editorState.livePreview = null;
      editorState.pageKey = 'root';
      editorState.selectedNodeKey = null;
      renderAll();
      refreshPreview();
      return;
    }
    if (capability === 'nav.back') {
      if ((editorState.livePreview?.stack || []).length) popLive(); else exitLive();
      return;
    }
    try {
      const qs = new URLSearchParams({
        bot: editorState.bot, mode: editorState.previewMode || 'draft',
        uid: String(editorState.previewUid || 0), name: editorState.previewName || '超级管理员',
        capability, args: args || '',
      });
      const res = await api(`/api/admin/menu-preview?${qs.toString()}`);
      if (!res || res.kind !== 'page' || !res.page) throw new Error('empty response');
      pushLive({ kind: 'capability', page: res.page, capability, args: args || '', label: label || capability });
    } catch (e) {
      toast(`该功能暂无独立页面预览（${e?.message || e}）`, 'error');
    }
  }

  async function openLiveNodePreview(node) {
    if (!node) return;
    try {
      const qs = new URLSearchParams({
        bot: editorState.bot, mode: editorState.previewMode || 'draft',
        uid: String(editorState.previewUid || 0), name: editorState.previewName || '超级管理员',
        node_key: node.node_key,
      });
      const res = await api(`/api/admin/menu-preview?${qs.toString()}`);
      if (!res || res.kind !== 'page' || !res.page) throw new Error('empty response');
      pushLive({ kind: 'node', page: res.page, label: node.icon ? `${node.icon}${node.label ? ' ' + node.label : ''}` : (node.label || '按钮预览') });
    } catch (e) {
      toast(`该按钮暂无独立页面预览（${e?.message || e}）`, 'error');
    }
  }

  async function openSearchCallbackPreview(callback) {
    const live = editorState.livePreview;
    const keyword = live && live.kind === 'message' ? live.input : '';
    if (!keyword) { toast('请先在预览手机里发送关键词，再点结果翻页', 'error'); return; }
    try {
      const res = await api('/api/admin/bot-simulate', {
        method: 'POST',
        body: { text: keyword, callback, uid: Number(editorState.previewUid || 0), name: editorState.previewName || '超级管理员' },
      });
      if (!res || !res.page) throw new Error('empty response');
      pushLive({ kind: 'message', page: res.page, input: keyword, label: keyword });
    } catch (e) {
      toast(`搜索翻页预览失败：${e?.message || e}`, 'error');
    }
  }

  async function simulateInput(raw) {
    const text = String(raw == null ? '' : raw).trim();
    if (!text) return;
    try {
      const res = await api('/api/admin/bot-simulate', {
        method: 'POST',
        body: { text, uid: Number(editorState.previewUid || 0), name: editorState.previewName || '超级管理员' },
      });
      if (!res || !res.page) throw new Error('empty response');
      editorState.livePreview = null;
      pushLive({ kind: 'message', page: res.page, input: text, label: text });
    } catch (e) {
      toast(`预览发送失败：${e?.message || e}`, 'error');
    }
  }

  function handleModuleButton(btn) {
    if (!btn) return;
    if (btn.kind === 'url' || btn.kind === 'webapp') {
      const u = safeUrl(btn.url || '');
      if (u) window.open(u, '_blank', 'noopener,noreferrer');
      else toast('按钮链接无效');
      return;
    }
    const cb = typeof btn.callback === 'string' ? btn.callback : '';
    if (cb.startsWith('a:')) {
      const rest = cb.slice(2);
      const idx = rest.indexOf(':');
      const capability = idx < 0 ? rest : rest.slice(0, idx);
      const args = idx < 0 ? '' : rest.slice(idx + 1);
      openLiveCapability(capability, args, btn.text || '');
      return;
    }
    if (cb.startsWith('s:')) {
      openSearchCallbackPreview(cb);
      return;
    }
    if (cb.startsWith('m:')) {
      const key = cb.slice(2).split(':')[0];
      if (nodeByKey(key)) { handlers.onPhoneButtonClick(key); return; }
    }
    toast(`预览按钮：${btn.text || ''}`);
  }

  const handlers = {
    changed: () => { markChanged(); updateTopStatus(); },
    rerender: () => { renderOutline(); renderInspectorPane(); renderLintBar(); },
    rerenderSoon: () => { if (handlers._outlineTimer) clearTimeout(handlers._outlineTimer); handlers._outlineTimer = setTimeout(() => { renderOutline(); }, 400); },
    rerenderPhone: renderPhonePane,
    onGoUp: () => {
      editorState.livePreview = null;
      const pk = editorState.pageKey || 'root';
      if (!pk.startsWith('p:')) return;
      const owner = nodeByKey(pk.slice(2));
      const nextPk = owner?.page_key || 'root';
      editorState.pageKey = nextPk;
      const nextOwner = nextPk.startsWith('p:') ? nodeByKey(nextPk.slice(2)) : null;
      editorState.selectedNodeKey = nextOwner?.node_key || null;
      renderAll();
      refreshPreview();
    },
    onPhoneBack: () => {
      if (editorState.livePreview) {
        if ((editorState.livePreview.stack || []).length) popLive(); else exitLive();
        return;
      }
      handlers.onGoUp();
    },
    onExitLive: exitLive,
    onSelectNode: (key) => {
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = false;
      editorState.selectedNodeKey = key || null;
      renderAll();
    },
    onOpenProfile: () => {
      editorState.livePreview = null;
      editorState.profileOpen = true;
      editorState.menuButtonOpen = false;
      renderAll();
    },
    onCloseProfile: () => {
      editorState.profileOpen = false;
      renderAll();
    },
    onOpenMenuButton: () => {
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = !editorState.menuButtonOpen;
      renderAll();
    },
    onCloseMenuButton: () => {
      editorState.menuButtonOpen = false;
      renderAll();
    },
    onEnterNode: (key) => {
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = false;
      editorState.pageKey = internalPageKey(key);
      editorState.selectedNodeKey = key;
      renderAll();
      refreshPreview();
    },
    onPhoneButtonClick: (key) => {
      const node = nodeByKey(key);
      if (!node) return;
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = false;
      if (hasChildren(key)) {
        editorState.pageKey = internalPageKey(key);
        editorState.selectedNodeKey = key;
        renderAll();
        refreshPreview();
      } else {
        editorState.selectedNodeKey = key;
        renderAll();
        const action = nodeAction(node);
        if (action && (action.verb === 'open_page' || action.verb === 'run')) openLiveNodePreview(node);
      }
    },
    onStageClick: () => {
      if (editorState.profileOpen) return;
      if (editorState.livePreview) { exitLive(); return; }
      if (editorState.menuButtonOpen) {
        editorState.menuButtonOpen = false;
        renderAll();
        return;
      }
      if (editorState.selectedNodeKey) {
        editorState.selectedNodeKey = null;
        renderAll();
      }
    },
    onModuleButton: handleModuleButton,
    onSimulateInput: simulateInput,
    onContextMenu: (ev, nodeKey) => {
      if (editorState.livePreview || editorState.profileOpen) return;
      if (editorState.menuButtonOpen) {
        editorState.menuButtonOpen = false;
        renderAll();
      }
      if (nodeKey && editorState.selectedNodeKey !== nodeKey) {
        editorState.selectedNodeKey = nodeKey;
        renderAll();
      }
      showContextMenu(ev, nodeKey, handlers);
    },
    onToggleHidden: (nodeKey) => {
      const node = nodeByKey(nodeKey);
      if (!node) return;
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = false;
      node.enabled = node.enabled === false;
      commitNow();
    },
    onAddButton: (opts = {}) => {
      if (!editorState.doc) return;
      const targetPage = editorState.pageKey || 'root';
      const ownerKey = nodeKeyOfPage(targetPage);
      if (ownerKey && nodeDepth(ownerKey) >= 3) {
        toast('菜单最多三级，这里不能再添加子按钮。');
        return;
      }
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = false;
      const node = addNode(targetPage, { ...opts });
      editorState.selectedNodeKey = node.node_key;
      commitNow();
    },
    onAddChild: (nodeKey) => {
      const node = nodeByKey(nodeKey);
      if (!node || nodeDepth(nodeKey) >= 3) { toast('菜单最多三级，这个按钮不能再加子按钮。'); return; }
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = false;
      const pk = convertToContainer(node);
      const child = addNode(pk, {});
      editorState.pageKey = pk;
      editorState.selectedNodeKey = child.node_key;
      commitNow();
    },
    onConvertContainer: (nodeKey) => {
      const node = nodeByKey(nodeKey);
      if (!node) return;
      if (nodeDepth(nodeKey) >= 3) { toast('菜单最多三级，这个按钮不能再进入下级菜单。'); return; }
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = false;
      convertToContainer(node);
      commitNow();
    },
    onInsertAfter: (nodeKey, newRow) => {
      const node = nodeByKey(nodeKey);
      if (!node) return;
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = false;
      if (newRow) {
        const anchorSlot = Number(node.slot) || 0;
        for (const sibling of childrenOf(node.page_key)) {
          if ((Number(sibling.slot) || 0) > anchorSlot) sibling.slot = (Number(sibling.slot) || 0) + 1;
        }
      }
      const created = addNode(node.page_key, { afterNodeKey: nodeKey, newRow });
      editorState.selectedNodeKey = created.node_key;
      commitNow();
    },
    onQuickNav: (nodeKey, verb) => {
      const pageKey = nodeKey ? nodeByKey(nodeKey)?.page_key : (editorState.pageKey || 'root');
      if (!pageKey) return;
      const ownerKey = nodeKey ? null : nodeKeyOfPage(pageKey);
      if (ownerKey && nodeDepth(ownerKey) >= 3) {
        toast('菜单最多三级，这里不能再添加子按钮。');
        return;
      }
      editorState.livePreview = null;
      editorState.profileOpen = false;
      editorState.menuButtonOpen = false;
      const ref = genActionRefFromChoice({ module_key: 'system', verb, target: '' });
      const node = addNode(pageKey, {
        label: verb === 'nav_back' ? '返回上一页' : '返回首页',
        icon: verb === 'nav_back' ? '🔙' : '🏠',
        ref,
        afterNodeKey: nodeKey || null,
      });
      editorState.selectedNodeKey = node.node_key;
      commitNow();
    },
    onDuplicate: (nodeKey) => {
      const node = nodeByKey(nodeKey);
      if (!node) return;
      editorState.livePreview = null;
      const clone = duplicateNode(nodeKey, { afterNodeKey: nodeKey });
      if (clone) {
        editorState.selectedNodeKey = clone.node_key;
        commitNow();
      }
    },
    onDelete: (nodeKey) => {
      const node = nodeByKey(nodeKey);
      if (!node) return;
      const hasInner = hasChildren(nodeKey);
      if (!confirm(`确认删除按钮「${node.icon || ''}${node.label || '未命名'}」？${hasInner ? '它下面的内部页和全部子按钮也会一起删除。' : ''}`)) return;
      editorState.livePreview = null;
      removeNode(nodeKey);
      editorState.selectedNodeKey = null;
      commitNow();
    },
  };  editorState._handlers = handlers;
  editorState.onPreview = () => {
    refreshTokenEditors();
    if (!editorState.preview && !editorState.livePreview) return;
    renderPhonePane();
  };
  editorState.onLint = () => { renderLintBar(); updateTopStatus(); };
  editorState.onSaved = () => { updateTopStatus(); };

  function updateTopStatus() {
    if (!top.isConnected) return;
    const saveText = editorState.saving ? '保存中…' : (editorState.hasMenu ? '已自动保存' : '尚未保存');
    document.querySelectorAll('[data-save-status]').forEach((el) => {
      el.textContent = saveText;
      if (el.classList.contains('menu-autosave')) el.classList.toggle('saved', editorState.hasMenu && !editorState.saving);
    });
    const pub = top.querySelector('[data-publish-btn]');
    if (pub) pub.disabled = !editorState.hasMenu || Boolean(editorState.lint?.errors?.length);
  }

  function renderTop() {
    top.replaceChildren();
    const botSelect = h('select', { class: 'input', onchange: (e) => {
      selectBot(e.target.value).then(() => { renderAll(); }).catch((err) => toast(`切换失败：${err?.message || err}`, 'error'));
    } });
    for (const b of editorState.systemBots) {
      const o = h('option', { value: b.username, text: `${b.name || b.title} (@${b.username})${b.is_env ? ' · 主 BOT' : ''}` });
      if (b.username === editorState.bot) o.selected = true;
      botSelect.append(o);
    }
    const publishState = editorState.publishedRevision
      ? h('span', { class: 'menu-publish-state is-published', text: `已发布 v${editorState.publishedRevision}` })
      : h('span', { class: 'menu-publish-state', text: '尚未发布' });
    const saveStatus = h('span', { class: `menu-autosave${editorState.hasMenu && !editorState.saving ? ' saved' : ''}`, 'data-save-status': '1', text: editorState.saving ? '保存中…' : (editorState.hasMenu ? '已自动保存' : '尚未保存') });
    const historyBtn = h('button', { type: 'button', class: 'btn', text: '历史版本', onclick: () => openHistoryModal(async () => { await loadBotMenu(editorState.bot); renderAll(); refreshPreview(); }) });
    const publishBtn = h('button', { type: 'button', class: 'btn btn-primary', 'data-publish-btn': '1', text: '发布', disabled: !editorState.hasMenu || Boolean(editorState.lint?.errors?.length), onclick: () => openPublishDialog(async () => { await loadBotMenu(editorState.bot); renderAll(); refreshPreview(); }) });
    const previewModeSel = h('select', { class: 'input menu-top-select', title: '预览版本', onchange: (e) => {
      editorState.previewMode = e.target.value; refreshPreview();
    } }, h('option', { value: 'draft', text: '草稿' }), h('option', { value: 'published', text: '已发布' }));
    previewModeSel.value = editorState.previewMode || 'draft';
    const identitySel = h('select', { class: 'input menu-top-select', title: '预览身份', onchange: (e) => {
      const [uid, name] = e.target.value.split('|');
      editorState.previewUid = Number(uid) || 0; editorState.previewName = name || '普通用户'; refreshPreview();
    } },
      h('option', { value: '0|普通用户', text: '普通用户' }),
      h('option', { value: '10001|群主', text: '群主' }),
      h('option', { value: '999|管理员', text: '管理员' }));
    identitySel.value = `${editorState.previewUid || 0}|${editorState.previewName || '普通用户'}`;
    const outlineOpen = outline.classList.contains('is-mobile-open');
    const outlineToggle = h('button', {
      type: 'button', class: 'btn btn-sm menu-outline-toggle',
      text: outlineOpen ? '收起按钮树' : '按钮树',
      'aria-expanded': String(outlineOpen),
      onclick: () => {
        const open = outline.classList.toggle('is-mobile-open');
        outlineToggle.textContent = open ? '收起按钮树' : '按钮树';
        outlineToggle.setAttribute('aria-expanded', String(open));
      },
    });
    top.append(
      h('div', { class: 'menu-top-group menu-bot-pick' },
        h('span', { class: 'menu-top-label', text: '系统 BOT' }), botSelect),
      h('div', { class: 'menu-top-group menu-top-status' }, publishState, saveStatus),
      outlineToggle,
      h('span', { class: 'menu-editor-spacer' }),
      h('div', { class: 'menu-top-group menu-top-preview' },
        h('label', { class: 'menu-top-field' }, h('span', { class: 'menu-top-label', text: '预览' }), previewModeSel),
        h('label', { class: 'menu-top-field' }, h('span', { class: 'menu-top-label', text: '身份' }), identitySel)),
      h('div', { class: 'menu-top-group menu-top-actions' },
        h('span', { class: 'menu-top-meta', title: '跟随此系统 BOT 的克隆 BOT 数量', text: `克隆 BOT ${editorState.followersCount}` }),
        historyBtn, publishBtn));
  }

  function renderOutline() {
    outline.replaceChildren();
    const selected = editorState.selectedNodeKey ? nodeByKey(editorState.selectedNodeKey) : null;
    if ((editorState.selectedNodeKey || null) !== outlineSelectedKey) {
      outlineSelectedKey = editorState.selectedNodeKey || null;
      editorState.outlineQuery = '';
    }
    const head = h('div', { class: 'menu-outline-head' },
      h('span', { text: selected ? '当前按钮树' : '按钮树' }));
    outline.append(head);
    const tree = h('div', { class: 'menu-outline-tree' });
    if (!editorState.doc || !selected) {
      tree.append(h('div', { class: 'menu-empty', text: editorState.doc ? '在手机屏点选一个按钮，这里显示它的按钮树。' : '还没有菜单。' }));
      outline.append(tree);
      return;
    }
    const search = h('input', {
      class: 'input', type: 'search', placeholder: '搜索当前按钮树…',
      value: editorState.outlineQuery || '', 'aria-label': '搜索当前按钮树',
    });
    search.addEventListener('input', () => { editorState.outlineQuery = search.value; renderTree(); });
    outline.append(search, tree);
    function matches(node, q) {
      if (!q) return true;
      if (`${node.icon || ''}${node.label || ''}`.toLowerCase().includes(q)) return true;
      return childrenOf(internalPageKey(node.node_key)).some((c) => matches(c, q));
    }
    function renderTree() {
      tree.replaceChildren();
      const selectedNow = nodeByKey(editorState.selectedNodeKey);
      if (!selectedNow) return;
      const q = (editorState.outlineQuery || '').trim().toLowerCase();
      const chain = [...pathTrail(selectedNow.page_key).filter(Boolean), selectedNow];
      const pathChild = new Map();
      for (let i = 0; i < chain.length - 1; i += 1) pathChild.set(chain[i].node_key, chain[i + 1].node_key);
      const build = (node) => {
        const active = selectedNow.node_key === node.node_key;
        const isAncestor = pathChild.has(node.node_key);
        const item = h('button', { type: 'button', class: `menu-outline-item${active ? ' is-active' : ''}`, onclick: () => {
          editorState.livePreview = null;
          editorState.profileOpen = false;
          editorState.menuButtonOpen = false;
          if (hasChildren(node.node_key)) {
            editorState.pageKey = internalPageKey(node.node_key);
            editorState.selectedNodeKey = node.node_key;
          } else {
            editorState.selectedNodeKey = node.node_key;
          }
          renderAll(); refreshPreview();
        } },
          h('span', { text: node.icon || '•' }),
          h('span', { class: 'menu-outline-name', text: node.label || '未命名按钮' }),
          isAncestor ? h('span', { class: 'menu-outline-tag', text: '上级' }) : null,
          hasChildren(node.node_key) ? h('span', { class: 'menu-outline-tag', text: '内部页' }) : null,
          node.enabled === false ? h('span', { class: 'menu-outline-tag', text: '已隐藏' }) : null);
        const wrap = h('div', {}, item);
        const allKids = childrenOf(internalPageKey(node.node_key));
        const kids = isAncestor
          ? allKids.filter((n) => n.node_key === pathChild.get(node.node_key))
          : allKids.filter((n) => matches(n, q));
        if (kids.length) {
          const childWrap = h('div', { class: 'menu-outline-children' });
          for (const c of kids) childWrap.append(build(c));
          wrap.append(childWrap);
        }
        return wrap;
      };
      tree.append(build(chain[0]));
      if (q && !matches(selectedNow, q)) {
        tree.append(h('div', { class: 'menu-empty', text: '当前按钮树中没有匹配的按钮。' }));
      }
    }
    renderTree();
  }
  function renderInspectorPane() {
    renderInspector(inspector, handlers);
  }

  function renderLintBar() {
    if (lintBar) { lintBar.remove(); lintBar = null; }
    const lint = editorState.lint;
    if (!lint || (!lint.errors?.length && !lint.warnings?.length)) return;
    const errors = lint.errors || [];
    const warnings = lint.warnings || [];
    lintBar = h('div', { class: `menu-lint-bar ${errors.length ? 'bad' : 'warn'}` });
    const first = errors[0] || warnings[0];
    const text = errors.length
      ? `还有 ${errors.length} 个问题需要先修正：${first.message}`
      : `有 ${warnings.length} 条提醒：${first.message}`;
    lintBar.append(h('span', { class: 'menu-lint-text', title: [...errors, ...warnings].map((x) => x.message).join('\n'), text }));
    const fixable = [...errors, ...warnings].some((x) => ['container_has_action', 'page_missing_exit'].includes(x.code));
    if (fixable) {
      lintBar.append(h('button', { type: 'button', class: 'btn btn-sm', text: '一键修复', onclick: async () => {
        const changed = applyAutoFix();
        if (!changed.length) { toast('没有可以自动修复的问题'); return; }
        markChanged(); renderAll(); await saveNow().catch(() => {}); toast(`已修复 ${changed.length} 项`);
      } }));
    }
    lintBar.append(h('button', { type: 'button', class: 'btn btn-sm', text: '查看全部', onclick: () => openIssuesModal() }));
    workspace.before(lintBar);
  }

  function openIssuesModal() {
    const lint = editorState.lint || { errors: [], warnings: [] };
    const modal = h('div', { class: 'menu-modal-backdrop' });
    const close = () => modal.remove();
    const box = h('div', { class: 'menu-modal' });
    const list = h('div', { class: 'menu-issue-list' });
    for (const e of lint.errors || []) list.append(h('div', { class: 'menu-issue', text: `需要修正：${e.message}${e.fix ? `（${e.fix}）` : ''}` }));
    for (const w of lint.warnings || []) list.append(h('div', { class: 'menu-issue warn', text: `提醒：${w.message}${w.fix ? `（${w.fix}）` : ''}` }));
    if (!list.childNodes.length) list.append(h('div', { class: 'menu-summary-line', text: '没有发现问题。' }));
    box.append(h('div', { class: 'menu-modal-head' }, h('b', { text: '检查结果' }), h('button', { type: 'button', class: 'btn btn-sm', text: '关闭', onclick: close })), list);
    modal.append(box);
    modal.addEventListener('mousedown', (e) => { if (e.target === modal) close(); });
    document.body.append(modal);
  }

  function renderCenter() {
    phoneRoot.replaceChildren();
    if (!editorState.doc) {
      const empty = h('div', { class: 'menu-empty-state' },
        h('b', { text: '这个系统 BOT 还没有菜单' }),
        h('span', { text: '从空白画布开始，或先用默认菜单模板搭好 9 个入口，再按需要调整。' }),
        h('div', { class: 'menu-inspector-actions' },
          h('button', { type: 'button', class: 'btn btn-primary', text: '＋ 新建菜单画布', onclick: async () => {
            editorState.doc = newBlankDoc(); editorState.hasMenu = true;
            markChanged(); renderAll(); await saveNow().catch(() => {});
          } }),
          h('button', { type: 'button', class: 'btn', text: '从模板新建', onclick: async () => {
            editorState.doc = ensureDocShape(editorState.defaultDoc || newBlankDoc()); editorState.hasMenu = true;
            markChanged(); renderAll(); await saveNow().catch(() => {});
          } })));
      phoneRoot.append(empty);
      return;
    }
    renderPhonePane();
  }

  function renderAll() {
    top.parentElement && renderTop();
    workspace.className = 'menu-workspace';
    renderOutline();
    renderCenter();
    renderInspectorPane();
    renderLintBar();
    updateTopStatus();
  }

  renderTop();
  renderAll();
  if (editorState.doc) {
    await refreshPreview();
  }
  return { body: pageRoot, actions: [] };
}
