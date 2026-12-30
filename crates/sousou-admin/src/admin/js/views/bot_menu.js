// 菜单编排（§10 左列 + §13.3 接口）：命令列表只读 + 覆盖 + 导航按钮 + 入口 + 启动编排。
//
// 左列 = 对象（私聊/频道/群组）→ 命令列表 → 只读流程步骤树；加两个固定节点（启动、主页）。
// 右面板 = 选中步骤的文案覆盖 / 选中按钮的 label 覆盖 / 导航按钮 / 入口 / 启动编排。
// 顶栏 = 品牌（菜单）选择器 + 已发布 vN + 发布。
import { afterMutation, api, h, toast } from '../core.js';

// 与后端 `EntryScope` / `OverrideTarget` / `OverrideField` / `OwnerKind` 同值。
const SCOPES = [
  { id: 'bot', label: 'BOT 私聊' },
  { id: 'channel', label: '频道' },
  { id: 'group', label: '群组' },
];
const FIELDS = [
  { id: 'title', label: '标题', kind: 'step' },
  { id: 'prompt', label: '正文', kind: 'step' },
  { id: 'placeholder', label: '输入框提示', kind: 'step' },
  { id: 'hint', label: '提示', kind: 'step' },
  { id: 'label', label: '按钮文字', kind: 'button' },
];
const OWNER_KINDS = [
  { id: 'home', label: '主页' },
  { id: 'start_welcome', label: '启动欢迎' },
  { id: 'command_step', label: '命令步骤' },
];
const ENTRY_KINDS = [
  { id: 'command_menu', label: '命令菜单' },
  { id: 'chat_menu_button', label: '菜单按钮' },
  { id: 'deep_link', label: '深链' },
  { id: 'start_flow', label: '启动编排' },
];

const state = {
  menuId: null,
  menus: [],
  commands: [],
  scope: 'bot',
  menu: null,
  overrides: [],
  navButtons: [],
  entries: [],
  startFlow: [],
  revisions: [],
  boundBots: [],
  affectedBots: [],
  selectedStep: null, // { command, stepId }
  selectedButton: null, // { id, label, kind, ref }
  // 中间手机预览（§10：左树 → 手机 → 右面板三栏）。`preview` 是
  // `/api/admin/menu-preview` 的返回：{kind:'page', page:{text, rows}} | {kind:'none', reason}。
  preview: null,
  previewKey: '', // 上次拉取用过的 key（menu|scope|command|step），变了才重新拉
};

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

const overrideKey = (kind, targetId, field) => `${kind}|${targetId}|${field}`;

function overrideOf(kind, targetId, field) {
  const hit = state.overrides.find(
    (o) => o.target_kind === kind && o.target_id === targetId && o.field === field,
  );
  return hit ? hit.value : '';
}

async function putOverride(kind, targetId, field, value) {
  await api(`/api/admin/menus/${state.menuId}/overrides`, {
    method: 'PUT',
    body: { target_kind: kind, target_id: targetId, field, value: value ?? '' },
  });
  toast(value ? '已保存覆盖' : '已恢复默认');
  await reload();
}

/** 可编辑文案字段：默认值（灰字）+ 输入框 + 「恢复默认」。 */
function copyField(kind, targetId, field, defValue, label) {
  const cur = overrideOf(kind, targetId, field);
  const input = h('input', {
    type: 'text',
    class: 'input',
    placeholder: defValue || '（默认）',
    value: cur,
    onchange: async (e) => {
      try {
        await putOverride(kind, targetId, field, e.target.value.trim());
      } catch (err) {
        toast(`保存失败：${err?.message || err}`, 'error');
      }
    },
  });
  const reset = h('button', {
    type: 'button',
    class: 'btn btn-sm',
    text: '恢复默认',
    disabled: !cur,
    onclick: async () => {
      try {
        await putOverride(kind, targetId, field, '');
      } catch (err) {
        toast(`恢复失败：${err?.message || err}`, 'error');
      }
    },
  });
  return h('div', { class: 'copy-field' },
    h('label', { text: label }),
    input,
    reset,
    h('div', { class: 'hint', text: `默认：${defValue || '（空）'}` }));
}

function stepKindLabel(kind) {
  switch (kind) {
    case 'ask': return '输入';
    case 'choose': return '选择';
    case 'show': return '展示';
    case 'call': return '调用';
    case 'done': return '结束';
    default: return kind || '';
  }
}

// ---------------------------------------------------------------------------
// 数据加载
// ---------------------------------------------------------------------------

async function loadCommands() {
  const res = await api('/api/admin/commands');
  state.commands = Array.isArray(res?.commands) ? res.commands : [];
}

async function loadMenu(menuId) {
  const res = await api(`/api/admin/menus/${encodeURIComponent(menuId)}`);
  state.menuId = Number(menuId);
  state.menu = res?.menu || null;
  state.overrides = Array.isArray(res?.overrides) ? res.overrides : [];
  state.navButtons = Array.isArray(res?.nav_buttons) ? res.nav_buttons : [];
  state.entries = Array.isArray(res?.entries) ? res.entries : [];
  state.startFlow = Array.isArray(res?.start_flow) ? res.start_flow : [];
  state.revisions = Array.isArray(res?.revisions) ? res.revisions : [];
  state.boundBots = Array.isArray(res?.bound_bots) ? res.bound_bots : [];
  state.affectedBots = Array.isArray(res?.affected_bots) ? res.affected_bots : [];
}

async function reload() {
  if (state.menuId != null) await loadMenu(state.menuId);
}

// ---------------------------------------------------------------------------
// 中间手机预览（§10 三栏：左树 → 手机 → 右面板）
// ---------------------------------------------------------------------------

/** 当前该预览哪一屏：选中的 `(scope, command, stepId)`；没选命令 = 无。 */
function previewTarget() {
  const sel = state.selectedStep;
  if (!sel?.command) return null;
  const cmd = state.commands.find((c) => c.name === sel.command && c.scope === state.scope);
  if (!cmd) return null;
  return { scope: state.scope, command: cmd.name, step: sel.stepId || null };
}

/** 拉手机预览（`/api/admin/menu-preview`）；同一 key 不重复拉。 */
async function loadPreview() {
  const tgt = previewTarget();
  const key = tgt ? `${state.menuId}|${tgt.scope}|${tgt.command}|${tgt.step || ''}` : '';
  if (key === state.previewKey) return;
  state.previewKey = key;
  state.preview = null;
  if (!tgt || state.menuId == null) return;
  const q = new URLSearchParams({ menu_id: String(state.menuId), command: tgt.command, scope: tgt.scope });
  if (tgt.step) q.set('step', tgt.step);
  try {
    state.preview = await api(`/api/admin/menu-preview?${q.toString()}`);
  } catch { state.preview = null; }
}

// ---------------------------------------------------------------------------
// 渲染
// ---------------------------------------------------------------------------

function renderBrandBar(rerender) {
  const select = h('select', {
    class: 'select',
    onchange: async (e) => {
      const id = Number(e.target.value);
      if (!id) return;
      try {
        await loadMenu(id);
        state.selectedStep = null;
        state.selectedButton = null;
        rerender();
      } catch (err) {
        toast(`切换品牌失败：${err?.message || err}`, 'error');
      }
    },
  });
  select.append(h('option', { value: '', text: '选择品牌…' }));
  for (const m of state.menus) {
    select.append(h('option', {
      value: String(m.id),
      text: m.brand_name,
      selected: Number(m.id) === Number(state.menuId),
    }));
  }
  const publishedNo = state.menu?.published_revision;
  const publishBtn = h('button', {
    type: 'button',
    class: 'btn btn-primary',
    text: '发布',
    disabled: state.menuId == null,
    onclick: async () => {
      try {
        const res = await api(`/api/admin/menus/${state.menuId}/publish`, {
          method: 'POST',
          body: { note: '' },
        });
        toast(`已发布 v${res.version_no ?? ''}`);
        await reload();
        rerender();
      } catch (err) {
        toast(`发布失败：${err?.message || err}`, 'error');
      }
    },
  });
  return h('div', { class: 'menu-brand-bar' },
    h('span', { class: 'label', text: '品牌（菜单）' }),
    select,
    h('span', { class: 'chip', text: publishedNo ? `已发布 v${publishedNo}` : '未发布' }),
    h('span', { class: 'grow' }),
    publishBtn);
}

function renderScopeTabs(rerender) {
  const wrap = h('div', { class: 'tabs' });
  for (const s of SCOPES) {
    wrap.append(h('button', {
      type: 'button',
      class: `tab${state.scope === s.id ? ' active' : ''}`,
      text: s.label,
      onclick: () => {
        state.scope = s.id;
        state.selectedStep = null;
        state.selectedButton = null;
        rerender();
      },
    }));
  }
  return wrap;
}

/** 左列：命令列表（只读）→ 步骤树（只读，只有文案/按钮能改）。 */
function renderCommandTree(rerender) {
  const list = h('div', { class: 'menu-tree' });
  const cmds = state.commands.filter((c) => c.scope === state.scope);
  if (!cmds.length) {
    list.append(h('div', { class: 'muted', text: '该对象下没有命令。' }));
    return list;
  }
  for (const cmd of cmds) {
    const open = state.selectedStep?.command === cmd.name;
    const head = h('button', {
      type: 'button',
      class: `tree-command${open ? ' open' : ''}`,
      text: `/${cmd.name}${cmd.admin_only ? ' · 管理员' : ''}`,
      title: cmd.description || '',
      onclick: () => {
        state.selectedStep = open ? null : { command: cmd.name, stepId: null };
        state.selectedButton = null;
        rerender();
      },
    });
    list.append(head);
    if (!open) continue;
    const steps = h('div', { class: 'tree-steps' });
    for (const step of cmd.steps) {
      const active = state.selectedStep?.stepId === step.id;
      const row = h('button', {
        type: 'button',
        class: `tree-step${active ? ' active' : ''}`,
        text: `步骤 ${step.id} · ${stepKindLabel(step.kind)}`,
        onclick: () => {
          state.selectedStep = { command: cmd.name, stepId: step.id };
          state.selectedButton = null;
          rerender();
        },
      });
      steps.append(row);
    }
    list.append(steps);
  }
  return list;
}

/** 右面板：选中步骤的文案覆盖 + 按钮 label 覆盖。 */
function renderStepPanel(rerender) {
  const sel = state.selectedStep;
  if (!sel?.stepId) {
    return h('div', { class: 'muted', text: '从左侧选一条命令，展开它的步骤。' });
  }
  const cmd = state.commands.find((c) => c.name === sel.command && c.scope === state.scope);
  const step = cmd?.steps.find((s) => s.id === sel.stepId);
  if (!step) return h('div', { class: 'muted', text: '步骤不存在。' });
  const panel = h('div', { class: 'panel' });
  panel.append(h('div', { class: 'panel-head' },
    h('b', { text: `/${cmd.name} · 步骤 ${step.id}（${stepKindLabel(step.kind)}，只读骨架）` })));

  // 文案覆盖字段（只对这些 kind 有意义的字段展示）。
  for (const f of FIELDS.filter((x) => x.kind === 'step')) {
    if (f.id === 'placeholder' && step.kind !== 'ask') continue;
    if (f.id === 'hint' && step.kind !== 'ask') continue;
    if (f.id === 'prompt' && step.kind === 'call') continue;
    panel.append(copyField('step', step.id, f.id, step[f.id] || '', f.label));
  }

  // 步骤上的按钮（Show 步）：改 label。
  if (step.buttons?.length) {
    const buttons = h('div', { class: 'step-buttons' });
    for (const b of step.buttons) {
      buttons.append(h('div', { class: 'step-button' },
        h('span', { class: 'badge', text: b.binding_kind === 'url' ? '外链' : '命令' }),
        h('span', { class: 'ref', text: b.binding_ref }),
        copyField('button', b.id, 'label', b.label, `按钮 ${b.id} 文字`)));
    }
    panel.append(buttons);
  }
  // 选择步的选项：改 label。
  if (step.options?.length) {
    const options = h('div', { class: 'step-buttons' });
    for (const o of step.options) {
      options.append(h('div', { class: 'step-button' },
        h('span', { class: 'badge', text: '选项' }),
        h('span', { class: 'ref', text: o.id }),
        copyField('button', o.id, 'label', o.label, `选项 ${o.id} 文字`)));
    }
    panel.append(options);
  }
  if (step.kind === 'call' && step.action) {
    panel.append(h('div', { class: 'hint', text: `调用动作：${step.action}（只读）` }));
  }
  // 下一步（只读）。
  if (step.next) {
    panel.append(h('div', { class: 'hint', text: `下一步：${step.next}` }));
  }
  return panel;
}

/** 右面板：主页 / 启动欢迎 / 命令步骤的编排按钮（nav_button 表）。 */
function renderNavButtons(rerender) {
  const panel = h('div', { class: 'panel' });
  panel.append(h('div', { class: 'panel-head' }, h('b', { text: '编排按钮（nav_button）' })));

  const ownerFilter = (kind) => state.navButtons.filter((b) => b.owner_kind === kind);
  for (const owner of OWNER_KINDS) {
    const rows = ownerFilter(owner.id);
    const block = h('div', { class: 'nav-owner' }, h('div', { class: 'sub', text: `${owner.label}（${rows.length}）` }));
    for (const b of rows) {
      block.append(h('div', { class: 'nav-row' },
        h('span', { class: 'badge', text: b.binding_kind === 'url' ? '外链' : '命令' }),
        h('span', { class: 'ref', text: b.binding_ref }),
        h('input', {
          type: 'text', class: 'input', value: b.label,
          onchange: async (e) => {
            try {
              await api(`/api/admin/menus/${state.menuId}/nav-buttons/${b.id}`, {
                method: 'PATCH', body: { label: e.target.value.trim() },
              });
              toast('已保存');
              await reload();
              rerender();
            } catch (err) { toast(`保存失败：${err?.message || err}`, 'error'); }
          },
        }),
        h('button', {
          type: 'button', class: 'btn btn-sm', text: '删除',
          onclick: async () => {
            if (!confirm(`删除按钮「${b.label}」？`)) return;
            try {
              await api(`/api/admin/menus/${state.menuId}/nav-buttons/${b.id}`, { method: 'DELETE' });
              toast('已删除');
              await reload();
              rerender();
            } catch (err) { toast(`删除失败：${err?.message || err}`, 'error'); }
          },
        })));
    }
    // 新增按钮：owner_kind 已定，选绑定类型 + ref + label。
    const kindSel = h('select', { class: 'select' },
      h('option', { value: 'command', text: '指向命令' }),
      h('option', { value: 'url', text: '外链' }));
    const refInput = h('input', { type: 'text', class: 'input', placeholder: '命令名 或 https://…' });
    const labelInput = h('input', { type: 'text', class: 'input', placeholder: '按钮文字' });
    block.append(h('div', { class: 'nav-row' },
      kindSel, refInput, labelInput,
      h('button', {
        type: 'button', class: 'btn btn-sm btn-primary', text: '添加',
        onclick: async () => {
          try {
            await api(`/api/admin/menus/${state.menuId}/nav-buttons`, {
              method: 'POST',
              body: {
                owner_kind: owner.id,
                binding_kind: kindSel.value,
                binding_ref: refInput.value.trim(),
                label: labelInput.value.trim(),
                sort: rows.length + 1,
              },
            });
            toast('已添加');
            await reload();
            rerender();
          } catch (err) { toast(`添加失败：${err?.message || err}`, 'error'); }
        },
      })));
    panel.append(block);
  }
  return panel;
}

/** 右面板：入口（entry 表）+ 启动编排。 */
function renderEntries(rerender) {
  const panel = h('div', { class: 'panel' });
  panel.append(h('div', { class: 'panel-head' }, h('b', { text: '入口（entry）' })));

  for (const kind of ENTRY_KINDS) {
    const rows = state.entries.filter((e) => e.kind === kind.id);
    const block = h('div', { class: 'entry-block' }, h('div', { class: 'sub', text: `${kind.label}（${rows.length}）` }));
    for (const e of rows) {
      block.append(h('div', { class: 'entry-row' },
        h('span', { class: 'ref', text: kind.id === 'start_flow' ? '启动序列' : e.ref_id }),
        h('button', {
          type: 'button', class: 'btn btn-sm', text: '删除',
          onclick: async () => {
            try {
              await api(
                `/api/admin/menus/${state.menuId}/entries/${kind.id}?ref=${encodeURIComponent(e.ref_id)}`,
                { method: 'DELETE' });
              toast('已删除');
              await reload();
              rerender();
            } catch (err) { toast(`删除失败：${err?.message || err}`, 'error'); }
          },
        })));
    }
    if (kind.id !== 'start_flow') {
      const input = h('input', { type: 'text', class: 'input', placeholder: '命令名 / 深链 ref' });
      block.append(h('div', { class: 'entry-row' }, input,
        h('button', {
          type: 'button', class: 'btn btn-sm btn-primary', text: '添加',
          onclick: async () => {
            try {
              await api(`/api/admin/menus/${state.menuId}/entries/${kind.id}`, {
                method: 'PUT', body: { ref: input.value.trim() },
              });
              toast('已添加');
              await reload();
              rerender();
            } catch (err) { toast(`添加失败：${err?.message || err}`, 'error'); }
          },
        })));
    } else {
      // 启动编排：序列化当前 state.startFlow 到 JSON 提交。
      block.append(renderStartFlowEditor(rerender));
    }
    panel.append(block);
  }
  return panel;
}

/** 启动编排编辑（welcome / command(N) / home，§5.1）。 */
function renderStartFlowEditor(rerender) {
  const wrap = h('div', { class: 'start-flow' });
  const steps = [...state.startFlow];
  const list = h('div', { class: 'start-flow-list' });
  steps.forEach((s, i) => {
    let text = s.kind;
    if (s.kind === 'command') text = `command(${s.command})`;
    list.append(h('div', { class: 'start-flow-row' },
      h('span', { text: `${i + 1}. ${text}` }),
      h('button', {
        type: 'button', class: 'btn btn-sm', text: '删',
        onclick: async () => {
          const next = steps.filter((_, idx) => idx !== i);
          await saveStartFlow(next, rerender);
        },
      })));
  });
  wrap.append(list);
  // 添加一行：welcome / home / command(N)
  const kindSel = h('select', { class: 'select' },
    h('option', { value: 'welcome', text: 'welcome' }),
    h('option', { value: 'home', text: 'home' }),
    h('option', { value: 'command', text: 'command' }));
  const cmdInput = h('input', { type: 'text', class: 'input', placeholder: '命令名（command 时）' });
  wrap.append(h('div', { class: 'start-flow-row' }, kindSel, cmdInput,
    h('button', {
      type: 'button', class: 'btn btn-sm btn-primary', text: '添加步骤',
      onclick: async () => {
        const kind = kindSel.value;
        const next = [...steps];
        if (kind === 'command') {
          const name = cmdInput.value.trim();
          if (!name) { toast('请填命令名', 'error'); return; }
          next.push({ kind: 'command', command: name });
        } else {
          next.push({ kind });
        }
        await saveStartFlow(next, rerender);
      },
    })));
  return wrap;
}

async function saveStartFlow(steps, rerender) {
  try {
    await api(`/api/admin/menus/${state.menuId}/entries/start_flow`, {
      method: 'PUT',
      body: { ref: JSON.stringify(steps) },
    });
    toast('已保存启动编排');
    await reload();
    rerender();
  } catch (err) {
    toast(`保存失败：${err?.message || err}`, 'error');
  }
}

/** 右面板：发布历史（可回滚）。 */
function renderRevisions(rerender) {
  const panel = h('div', { class: 'panel' });
  panel.append(h('div', { class: 'panel-head' }, h('b', { text: '发布历史（revision）' })));
  if (!state.revisions.length) {
    panel.append(h('div', { class: 'muted', text: '还没有发布过版本。' }));
    return panel;
  }
  for (const rev of state.revisions) {
    panel.append(h('div', { class: 'rev-row' },
      h('b', { text: `#${rev.id}` }),
      h('span', { text: `${String(rev.published_at || '').replace('T', ' ').slice(0, 16)}` }),
      h('button', {
        type: 'button', class: 'btn btn-sm', text: '回滚到此版',
        onclick: async () => {
          if (!confirm(`回滚到 #${rev.id}？当前三张表会被替换，历史保留。`)) return;
          try {
            await api(`/api/admin/menus/${state.menuId}/rollback`, {
              method: 'POST', body: { revision_id: rev.id, note: '' },
            });
            toast('已回滚');
            await reload();
            rerender();
          } catch (err) { toast(`回滚失败：${err?.message || err}`, 'error'); }
        },
      })));
  }
  return panel;
}

function renderBoundBots(menu) {
  const panel = h('div', { class: 'panel' });
  panel.append(h('div', { class: 'panel-head' }, h('b', { text: '绑定 BOT' })));
  if (!state.boundBots.length) {
    panel.append(h('div', { class: 'muted', text: '暂无系统 BOT 绑定这个品牌。' }));
  } else {
    panel.append(h('div', { class: 'chip-row', text: state.boundBots.map((u) => `@${u}`).join(' · ') }));
  }
  if (state.affectedBots.length > state.boundBots.length) {
    panel.append(h('div', { class: 'hint', text: `受影响（含克隆）：${state.affectedBots.map((u) => `@${u}`).join(' · ')}` }));
  }
  return panel;
}

/**
 * 中间手机（§10 三栏）：选中步骤 → `/api/admin/menu-preview` 的屏幕（文案 + 按钮行）。
 * 没选命令时显示引导；`preview.kind === 'none'` 时显示原因（`command_not_found` 等）。
 * 只读预览——点按钮不触发动作（按钮文字/顺序是编排改的东西，点它只高亮）。
 */
function renderPhonePane() {
  const stage = h('div', { class: 'menu-phone phone-stage' },
    h('div', { class: 'phone-mount' }, h('div', { class: 'phone-shell' }, renderPhoneScreen())));
  return stage;
}

function renderPhoneScreen() {
  const screen = h('div', { class: 'phone-screen' });
  const brandName = String(state.menu?.brand_name || '品牌');
  const scopeLabel = (SCOPES.find((s) => s.id === state.scope) || {}).label || 'BOT 私聊';
  const tgt = previewTarget();

  // 头部：头像 + 品牌名 + 当前对象/命令（与旧手机一致，可看出「在哪个对象下」）。
  screen.append(h('div', { class: 'phone-chat-head' },
    h('span', { class: 'phone-avatar', text: brandName.trim().slice(0, 1) || 'B' }),
    h('div', { class: 'phone-chat-title' },
      h('b', { text: brandName }),
      h('span', { text: tgt ? `${scopeLabel} · /${tgt.command}` : scopeLabel }))));

  const chat = h('div', { class: 'phone-chat' });
  if (!state.menu) {
    chat.append(h('div', { class: 'phone-bot-card' },
      h('div', { class: 'phone-text-area' },
        h('div', { class: 'phone-text', text: '先在顶栏选一个品牌（菜单）。' }))));
  } else if (!tgt) {
    chat.append(h('div', { class: 'phone-bot-card' },
      h('div', { class: 'phone-text-area' },
        h('div', { class: 'phone-text', text: '从左列选一条命令、展开它的步骤，这里会显示这一步在 Telegram 里的样子。' }))));
  } else {
    // 用户发出的那条命令（右侧小气泡）+ Bot 回的卡片（文案 + 键盘）。
    chat.append(h('div', { class: 'phone-out-row' },
      h('div', { class: 'phone-out-bubble' }, h('span', { text: `/${tgt.command}` }), h('small', { text: '✓✓' }))));
    const card = h('div', { class: 'phone-bot-card' });
    const page = state.preview?.kind === 'page' ? state.preview.page : null;
    const textEl = h('div', { class: 'phone-text' });
    if (page && page.text) textEl.textContent = String(page.text);
    else if (state.preview?.kind === 'none') {
      textEl.textContent = `（这步没有可预览的文案 · ${state.preview.reason || 'none'}）`;
    } else textEl.textContent = '（加载中…）';
    card.append(h('div', { class: 'phone-text-area' }, textEl));
    const rows = page?.rows || [];
    if (rows.length) {
      const kb = h('div', { class: 'phone-kb' });
      for (const row of rows) {
        const rowEl = h('div', { class: 'phone-kb-row' });
        for (const b of row) {
          rowEl.append(h('button', {
            type: 'button', class: 'phone-kb-btn', text: b.text || '按钮',
            title: b.kind === 'url' ? `外链：${b.url || ''}` : (b.callback || ''),
          }));
        }
        kb.append(rowEl);
      }
      card.append(kb);
    }
    chat.append(card);
  }
  screen.append(chat);

  // composer：菜单按钮文案（品牌字段）+ 输入框占位（只读，代表真实客户端）。
  const menuChipText = String(state.menu?.menu_button || '{品牌}发现')
    .replace(/\{品牌\}|\{brand\}/g, brandName);
  screen.append(h('div', { class: 'phone-compose' },
    h('span', { class: 'phone-bot-chip', text: menuChipText }),
    h('input', { type: 'text', class: 'phone-input', placeholder: '在手机里输入消息…（预览）', disabled: true })));
  return screen;
}

function renderBrandPanel(menu) {
  // 品牌三字段（品牌名 / 官方频道 / 菜单按钮文案）—— 菜单行（menus 表）。
  const panel = h('div', { class: 'panel' });
  panel.append(h('div', { class: 'panel-head' }, h('b', { text: '品牌配置（menus 表）' })));
  if (!menu) return panel;
  const fields = [
    ['brand_name', '品牌名'],
    ['official_channel', '官方频道'],
    ['menu_button', '菜单按钮文案'],
  ];
  let draft = { ...menu };
  for (const [key, label] of fields) {
    panel.append(h('div', { class: 'copy-field' },
      h('label', { text: label }),
      h('input', {
        type: 'text', class: 'input', value: draft[key] || '',
        onchange: (e) => { draft[key] = e.target.value.trim(); },
      })));
  }
  panel.append(h('div', { class: 'toolbar' },
    h('button', {
      type: 'button', class: 'btn btn-primary', text: '保存品牌',
      onclick: async () => {
        try {
          await api(`/api/admin/menus/${state.menuId}/brand`, {
            method: 'POST',
            body: { brand_name: draft.brand_name, official_channel: draft.official_channel, menu_button: draft.menu_button },
          });
          toast('已保存品牌');
          await reload();
        } catch (err) { toast(`保存失败：${err?.message || err}`, 'error'); }
      },
    })));
  return panel;
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

export async function renderBots() {
  const rerender = () => { afterMutation(); };
  try {
    const menusRes = await api('/api/admin/menus');
    state.menus = Array.isArray(menusRes?.menus) ? menusRes.menus : [];
    await loadCommands();
  } catch (err) {
    return {
      body: h('div', { class: 'error-panel' },
        h('p', { text: `加载失败：${err?.message || err}` })),
    };
  }

  // 首次进页：选第一个品牌。
  if (state.menuId == null) {
    const first = state.menus[0]?.id;
    if (first != null) {
      try { await loadMenu(first); } catch { /* 空菜单也能渲染 */ }
    }
  } else if (!state.menus.some((m) => Number(m.id) === Number(state.menuId))) {
    state.menuId = state.menus[0]?.id ?? null;
    state.menu = null;
    if (state.menuId != null) {
      try { await loadMenu(state.menuId); } catch { /* ignore */ }
    }
  }

  await loadPreview();
  const body = h('div', { class: 'menu-orchestrator' });
  body.append(renderBrandBar(rerender));
  body.append(h('div', { class: 'menu-layout' },
    h('div', { class: 'menu-left' },
      renderScopeTabs(rerender),
      renderCommandTree(rerender)),
    renderPhonePane(),
    h('div', { class: 'menu-right' },
      renderStepPanel(rerender),
      renderNavButtons(rerender),
      renderEntries(rerender),
      renderRevisions(rerender),
      renderBoundBots(state.menu),
      renderBrandPanel(state.menu))));
  return { body };
}
