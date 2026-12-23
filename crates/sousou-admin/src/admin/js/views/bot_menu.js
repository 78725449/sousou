import { h, toast, formDialog } from '../core.js';
import {
  editorState, loadBotMenu, selectBot, newBlankDoc, ensureDoc, ensureDocShape, ensurePage,
  nodeByKey, hasChildren, childrenOf, nodeDepth, nodeAction, addNode, removeNode, duplicateNode,
  convertToContainer, assignAction, clearNodeAction, genActionRefFromChoice, internalPageKey,
  markChanged, saveNow, refreshPreview, publishMenu, rollbackMenu, applyAutoFix, scheduleSave,
  pathTrail, nodeKeyOfPage, randomKey,
} from './menu_editor/state.js';
import { renderPhone } from './menu_editor/phone.js';
import { showContextMenu, closeContextMenu } from './menu_editor/context.js';
import { openPalette } from './menu_editor/palette.js';
import { renderInspector } from './menu_editor/inspector.js';


function previewButtonHandler(btn) {
  toast('这是功能页内部按钮，由功能模块提供；菜单编排只需要配置进入这个页面的入口。');
}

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
  const lintBar = h('div', { class: 'menu-lint-bar' });
  const phoneRoot = h('div', { class: 'phone-mount' });
  const inspector = h('aside', { class: 'bot-inspector' });
  const designer = h('div', { class: 'bot-designer' }, phoneStage, inspector);
  phoneStage.append(phoneRoot);
  workspace.append(outline, designer);
  pageRoot.append(h('div', { class: 'menu-editor' }, top, lintBar, workspace));

  const handlers = {
    changed: () => { markChanged(); updateTopStatus(); },
    rerender: () => { renderOutline(); renderInspectorPane(); renderLintBar(); },
    rerenderSoon: () => { if (handlers._outlineTimer) clearTimeout(handlers._outlineTimer); handlers._outlineTimer = setTimeout(() => { renderOutline(); }, 400); },
    rerenderPhone: () => { if (editorState.doc) { phoneRoot.replaceChildren(); renderPhone(phoneRoot, handlers); } },
    onGoUp: () => {
      const pk = editorState.pageKey || 'root';
      if (!pk.startsWith('p:')) return;
      const owner = nodeByKey(pk.slice(2));
      editorState.pageKey = owner?.page_key || 'root';
      editorState.selectedNodeKey = null; renderAll(); refreshPreview();
    },
    onSelectNode: (key) => { editorState.selectedNodeKey = key || null; renderAll(); refreshPreview(); },
    onEnterNode: (key) => {
      editorState.pageKey = internalPageKey(key);
      editorState.selectedNodeKey = key;
      renderAll(); refreshPreview();
    },
    onPhoneButtonClick: (key) => {
      const node = nodeByKey(key);
      if (!node) return;
      if (hasChildren(key)) {
        editorState.pageKey = internalPageKey(key);
        editorState.selectedNodeKey = key;
      } else {
        editorState.selectedNodeKey = key;
      }
      renderAll(); refreshPreview();
    },
    onStageClick: () => {
      if (editorState.selectedNodeKey) {
        editorState.selectedNodeKey = null;
        renderAll(); refreshPreview();
      }
    },
    onModuleButton: previewButtonHandler,
    onContextMenu: (ev, nodeKey) => showContextMenu(ev, nodeKey, handlers),
    onAddButton: (opts = {}) => {
      if (!editorState.doc) return;
      openPalette({ pageKey: editorState.pageKey || 'root', onPick: (choice) => {
        const ref = choice ? genActionRefFromChoice(choice) : null;
        const node = addNode(editorState.pageKey || 'root', { ...opts, ref });
        editorState.selectedNodeKey = node.node_key;
        markChanged(); renderAll(); saveNow().catch(() => {});
      } });
    },
    onAddChild: (nodeKey) => {
      const node = nodeByKey(nodeKey);
      if (!node || nodeDepth(nodeKey) >= 3) { toast('菜单最多三级，这个按钮不能再加子按钮。'); return; }
      const pk = convertToContainer(node);
      editorState.pageKey = pk;
      editorState.selectedNodeKey = nodeKey;
      markChanged(); renderAll();
      openPalette({ pageKey: pk, onPick: (choice) => {
        const ref = choice ? genActionRefFromChoice(choice) : null;
        const child = addNode(pk, { ref });
        editorState.selectedNodeKey = child.node_key;
        markChanged(); renderAll(); saveNow().catch(() => {});
      } });
    },
    onInsertAfter: (nodeKey, newRow) => {
      const node = nodeByKey(nodeKey);
      if (!node) return;
      openPalette({ pageKey: node.page_key, onPick: (choice) => {
        const ref = choice ? genActionRefFromChoice(choice) : null;
        const created = addNode(node.page_key, { afterNodeKey: nodeKey, newRow, ref });
        editorState.selectedNodeKey = created.node_key;
        markChanged(); renderAll(); saveNow().catch(() => {});
      } });
    },
    onQuickNav: (nodeKey, verb) => {
      const pageKey = nodeKey ? nodeByKey(nodeKey)?.page_key : (editorState.pageKey || 'root');
      if (!pageKey) return;
      const ref = genActionRefFromChoice({ module_key: 'system', verb, target: '' });
      const node = addNode(pageKey, {
        label: verb === 'nav_back' ? '返回上一页' : '返回首页',
        icon: verb === 'nav_back' ? '🔙' : '🏠',
        ref,
        afterNodeKey: nodeKey || null,
      });
      editorState.selectedNodeKey = node.node_key;
      markChanged(); renderAll(); saveNow().catch(() => {});
    },
    onDuplicate: (nodeKey) => {
      const node = nodeByKey(nodeKey);
      if (!node) return;
      const clone = duplicateNode(nodeKey, { afterNodeKey: nodeKey });
      if (clone) {
        editorState.selectedNodeKey = clone.node_key;
        markChanged(); renderAll(); saveNow().catch(() => {});
      }
    },
    onDelete: (nodeKey) => {
      const node = nodeByKey(nodeKey);
      if (!node) return;
      const hasInner = hasChildren(nodeKey);
      if (!confirm(`确认删除按钮「${node.icon || ''}${node.label || '未命名'}」？${hasInner ? '它下面的内部页和全部子按钮也会一起删除。' : ''}`)) return;
      removeNode(nodeKey);
      editorState.selectedNodeKey = null;
      markChanged(); renderAll(); saveNow().catch(() => {});
    },
  };
  editorState._handlers = handlers;
  editorState.onPreview = () => {
    if (!editorState.preview) return;
    phoneRoot.replaceChildren();
    renderPhone(phoneRoot, handlers);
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
    top.append(
      h('div', { class: 'menu-top-group menu-bot-pick' },
        h('span', { class: 'menu-top-label', text: '系统 BOT' }), botSelect),
      h('div', { class: 'menu-top-group menu-top-status' }, publishState, saveStatus),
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
    const head = h('div', { class: 'menu-outline-head' },
      h('span', { text: '菜单结构' }),
      h('span', { class: 'menu-outline-tag', text: `${editorState.doc?.nodes?.length || 0} 个按钮` }));
    const search = h('input', { class: 'input', type: 'search', placeholder: '搜索按钮…', value: editorState.outlineQuery || '' });
    const tree = h('div', { class: 'menu-outline-tree' });
    search.addEventListener('input', () => { editorState.outlineQuery = search.value; renderTree(); });
    outline.append(head, search, tree);
    function matches(node, q) {
      if (!q) return true;
      if (`${node.icon || ''}${node.label || ''}`.toLowerCase().includes(q)) return true;
      return childrenOf(internalPageKey(node.node_key)).some((c) => matches(c, q));
    }
    function renderTree() {
      tree.replaceChildren();
      if (!editorState.doc) { tree.append(h('div', { class: 'menu-empty', text: '还没有菜单。' })); return; }
      const q = (editorState.outlineQuery || '').trim().toLowerCase();
      const roots = childrenOf('root').filter((n) => matches(n, q));
      if (!roots.length) { tree.append(h('div', { class: 'menu-empty', text: q ? '没有匹配的按钮。' : '还没有按钮。' })); return; }
      const build = (node) => {
        const active = editorState.selectedNodeKey === node.node_key || editorState.pageKey === internalPageKey(node.node_key);
        const item = h('button', { type: 'button', class: `menu-outline-item${active ? ' is-active' : ''}`, onclick: () => {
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
          hasChildren(node.node_key) ? h('span', { class: 'menu-outline-tag', text: '内部页' }) : null,
          node.enabled === false ? h('span', { class: 'menu-outline-tag', text: '已停用' }) : null);
        const wrap = h('div', {}, item);
        const kids = childrenOf(internalPageKey(node.node_key)).filter((n) => matches(n, q));
        if (kids.length) {
          const childWrap = h('div', { class: 'menu-outline-children' });
          for (const c of kids) childWrap.append(build(c));
          wrap.append(childWrap);
        }
        return wrap;
      };
      for (const n of roots) tree.append(build(n));
    }
    renderTree();
  }

  function renderInspectorPane() {
    renderInspector(inspector, handlers);
  }

  function renderLintBar() {
    lintBar.replaceChildren();
    const lint = editorState.lint;
    if (!lint || (!lint.errors?.length && !lint.warnings?.length)) {
      lintBar.className = 'menu-lint-bar is-hidden';
      return;
    }
    const errors = lint.errors || [];
    const warnings = lint.warnings || [];
    lintBar.className = `menu-lint-bar ${errors.length ? 'bad' : 'warn'}`;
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
    renderPhone(phoneRoot, handlers);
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
