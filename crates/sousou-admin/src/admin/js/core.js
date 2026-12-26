// ?? DOM/???/API/??/??/??/??????????????????????
import { currentRoute, renderCurrentRoute, showLogin } from './navigation.js';

export const $ = (sel, root = document) => root.querySelector(sel);

export function append(el, children) {
  for (const c of children.flat(Infinity)) {
    if (c == null || c === false) continue;
    el.append(c instanceof Node ? c : String(c));
  }
}

/** Element builder. Props: class, text, style (object), dataset, on* listeners, attributes. */

export function h(tag, props = {}, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k === 'class') el.className = v;
    else if (k === 'text') el.textContent = v;
    else if (k === 'style') Object.assign(el.style, v);
    else if (k === 'dataset') Object.assign(el.dataset, v);
    else if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2), v);
    else el.setAttribute(k, v === true ? '' : String(v));
  }
  append(el, children);
  return el;
}

export const SVG_NS = 'http://www.w3.org/2000/svg';

export function s(tag, attrs = {}, ...children) {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) if (v != null) el.setAttribute(k, String(v));
  append(el, children);
  return el;
}

/** Only http(s) URLs become links; anything else (javascript:, data:, garbage) renders as text. */

export function safeUrl(raw) {
  try {
    const url = new URL(String(raw), location.origin);
    return url.protocol === 'https:' || url.protocol === 'http:' ? url.href : null;
  } catch {
    return null;
  }
}

export function extLink(url, text) {
  const href = safeUrl(url);
  return href
    ? h('a', { href, target: '_blank', rel: 'noopener noreferrer', class: 'wrap-anywhere', text: text ?? url })
    : h('span', { class: 'wrap-anywhere', text: text ?? String(url ?? '') });
}

/** `@name`, `name`, `t.me/name`, `t.me/name/42` -> https://t.me/... ; otherwise null. */

export function telegramUrl(target) {
  const t = String(target || '').trim();
  const m = t.match(/^(?:https?:\/\/)?(?:www\.)?(?:t\.me|telegram\.me)\/(?:s\/)?([A-Za-z0-9_]{4,32})(\/\d+)?/) ||
    t.match(/^@?([A-Za-z0-9_]{4,32})$/);
  return m ? `https://t.me/${m[1]}${m[2] || ''}` : null;
}

// ============================================================================
// Formatting
// ============================================================================

export const nf = new Intl.NumberFormat('zh-CN');

export const compactNf = new Intl.NumberFormat('zh-CN', { notation: 'compact', maximumFractionDigits: 1 });

export const dtf = new Intl.DateTimeFormat('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false });

export const dtfYear = new Intl.DateTimeFormat('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false });

export const fmtNum = (n) => nf.format(Number(n) || 0);

export const fmtCompact = (n) => (Math.abs(Number(n) || 0) < 10000 ? fmtNum(n) : compactNf.format(Number(n)));

export const fmtPct = (part, whole) => (whole > 0 ? `${((part / whole) * 100).toFixed(1)}%` : '—');

export function money(cents) {
  const v = (Number(cents) || 0) / 100;
  return `${v < 0 ? '-' : ''}$${Math.abs(v).toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
}

export function signedMoney(cents) {
  return `${cents > 0 ? '+' : ''}${money(cents)}`;
}

export function fmtTime(iso) {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  return (d.getFullYear() === new Date().getFullYear() ? dtf : dtfYear).format(d);
}

export const time = (iso) => h('time', { datetime: iso || null, text: fmtTime(iso) });

export const toCents = (usd) => Math.round(parseFloat(usd) * 100);

export const LABELS = {
  placement: { top_keyword: '关键词排名', button_sponsor: '底部按钮', inline_top: '内联置顶', brand: '品牌认证', search_top: '搜索顶部轮播' },
  audit: { pending: ['待审核', 'warn'], approved: ['已通过', 'good'], rejected: ['已驳回', 'bad'] },
  withdrawal: { pending: ['待打款', 'warn'], paid: ['已打款', 'good'], rejected: ['已驳回', 'bad'] },
  report: { open: ['待处理', 'warn'], resolved: ['已下架', 'good'], dismissed: ['已忽略', ''] },
  peer: { indexed: ['已索引', 'good'], hidden: ['已隐藏', ''] },
  indexDrift: { ok: ['一致', 'good'], missing_in_index: ['索引缺失', 'bad'], extra_in_index: ['索引多余', 'bad'], latest_mismatch: ['最新消息不一致', 'warn'] },
  submission: { pending_review: ['待审核', 'warn'], pending_rating: ['待评级', 'orange'], approved: ['已通过', 'good'], rejected: ['未通过', 'bad'], human_rejected: ['已驳回', 'bad'], down: ['已下架', 'bad'] },
  verdict: { accept: ['通过', 'good'], reject: ['拒绝', 'bad'], review: ['待人工', 'warn'] },
  reviewSource: { rules: '规则', ai: 'AI', admin: '人工' },
  reason: {
    gambling: '网赌推广', fraud: '诈骗 / 洗钱', csam: '涉未成年', off_language: '非中文', policy: '违规',
    needs_human: '需人工判断', admin: '人工拒绝', csam_suspect: '疑似涉未成年（优先处理）',
    too_small: '规模太小', spam_directory: '导航刷量号', duplicate: '重复（同一群的别名）',
    pure_ad: '纯广告号（只有联系方式）', keyword_stuffing: '关键词堆砌的广告号', ai_gambling: '网赌（双模型共识）', ai_fraud: '诈骗 / 灰产（双模型共识）', ai_illegal: '违法（双模型共识）',
  },
  account: { healthy: ['正常', 'good'], flood_wait: ['限流中', 'warn'], banned: ['已封禁', 'bad'], disabled: ['已停用', ''] },
  queue: { queued: ['排队中', 'warn'], processing: ['采集中', 'warn'], indexed: ['已收录', 'good'], rejected: ['不可收录', ''], failed: ['失败，稍后重试', 'bad'] },
  taskState: { queued: ['待采集', 'warn'], processing: ['采集中', 'warn'], done: ['完成', 'good'], failed: ['失败', 'bad'] },
  searchTaskState: { running: ['进行中', 'warn'], done: ['完成', 'good'], failed: ['失败', 'bad'] },
  searchSource: { bot_private: 'Bot 私聊', own_search_group: '自有搜索群', miniapp: 'MiniApp', inline_query: '内联查询', deep_link: '深链', interpush: '互推', admin_preview: '后台预览' },
  peerType: { channel: '频道', group: '群组', forum: '论坛群' },
  quality: { high: ['高质量', 'good'], normal: ['普通', ''], low: ['低质', 'warn'], invalid: ['无效', 'bad'] },
  docKind: { channel: '频道', group: '群组', video: '视频', file: '文件', audio: '音乐', photo: '图片', post: '消息', article: '消息', bot: '机器人', music: '音乐', message: '消息' },
  payment: { created: ['已创建', ''], pending: ['待支付', 'warn'], paid: ['已支付', 'good'], expired: ['已过期', ''], failed: ['失败', 'bad'] },
  txKind: {
    usdt_deposit: 'USDT 充值', admin_credit: '后台上分', admin_debit: '后台扣减', ad_spend: '广告消耗',
    group_uv_reward: '群搜索分成', earning_to_ad_swap: '收益兑换推广金', withdraw_request: '提现冻结', withdraw_refund: '提现退回',
    promo_reward: '推广任务奖励', invite_reward: '邀请奖励', search_reward: '好友搜索返佣',
    channel_revenue: '渠道分成', earning_clawback: '收益回收', ad_purchase: '广告购买', ad_refund: '广告退款',
  },
  balance: { ad: '推广金', earning: '群收益' },
  action: {
    'ad.approve': '通过广告', 'ad.reject': '驳回广告', 'ad.pause': '暂停广告', 'ad.resume': '恢复广告',
    'ad_slot.create': '新增广告位', 'ad_slot.update': '更新广告位', 'ad_slot.delete': '删除广告位',
    'ad_order.approve': '通过广告订单', 'ad_order.reject': '驳回广告订单', 'ad_order.deliver': '确认广告投放',
    'ad_order.issue': '标记投放异常', 'ad_order.refund': '退款广告订单',
    'wallet.adjust': '调整余额', 'withdrawal.paid': '提现已打款', 'withdrawal.reject': '驳回提现',
    'earning_rules.update': '更新收益规则', 'earnings.settle': '结算收益',
    'content.takedown': '下架内容', 'report.resolve': '处理举报', 'blacklist.remove': '删除黑名单规则',
    'weights.update': '更新排序权重',
    'peer.approve': '通过频道', 'peer.reject': '拒绝频道',
    'curation.rereview.start': '开始重新审核', 'curation.rereview.done': '重新审核完成',
    'vectors.rebuild.start': '开始重建语义向量', 'vectors.rebuild.done': '语义向量重建完成',
    'crawler.seed_import': '批量导入种子',
    'keywords.update': '修改命中规则', 'keywords.reset': '命中规则恢复默认',
  },
  rule: { peer_id: '频道 ID', username: '用户名', keyword: '关键词', regex: '正则' },
  mode: { FullAccess: '无限制', SafeIos: 'iOS 合规' },
};

// Same thresholds as sousou_algo::quality::QualityTier.

export function qualityTier(q) {
  return q >= 0.65 ? 'high' : q >= 0.4 ? 'normal' : q >= 0.2 ? 'low' : 'invalid';
}

export function badge(map, key) {
  const entry = map[key] ?? key ?? '—';
  const [text, tone] = Array.isArray(entry) ? entry : [entry, ''];
  return h('span', { class: `badge ${tone}`.trim(), text });
}

// ============================================================================
// Auth & API
// ============================================================================

export const TOKEN_KEY = 'sousou_admin_token';

export let memoryToken = '';

export const auth = {
  get token() {
    let stored = '';
    try { stored = sessionStorage.getItem(TOKEN_KEY) || localStorage.getItem(TOKEN_KEY) || ''; } catch { /* storage blocked */ }
    return stored || memoryToken;
  },
  set(token, remember) {
    memoryToken = token;
    try {
      (remember ? localStorage : sessionStorage).setItem(TOKEN_KEY, token);
      (remember ? sessionStorage : localStorage).removeItem(TOKEN_KEY);
    } catch { /* keep the in-memory copy */ }
  },
  clear() {
    memoryToken = '';
    try { localStorage.removeItem(TOKEN_KEY); sessionStorage.removeItem(TOKEN_KEY); } catch { /* ignore */ }
  },
};

// 品牌配置（/api/admin/brand）：后台壳层与 Bot 共用同一份可配置品牌，不硬编码品牌名。

export let brandState = { name: '搜搜', latin: 'SouSou', official_channel: '', backup_bot: '', menu_button: '{英文}发现' };

export function applyBrandChrome(brand) {
  if (!brand) return;
  brandState = { ...brandState, ...brand };
  const label = $('.brand-text b');
  if (label) label.textContent = brandState.name;
  const route = currentRoute();
  const section = route && route.section;
  if (section) document.title = `${section.label} · ${brandState.name}运营后台`;
}

export function currentBrandState() { return brandState; }

export function setBrandState(patch) { brandState = { ...brandState, ...patch }; }

export class ApiError extends Error {
  constructor(status, body) {
    super(typeof body === 'object' && body?.error ? body.error : `HTTP ${status}`);
    this.status = status;
    this.body = body;
  }
}

export async function api(path, { method = 'GET', body } = {}) {
  let res;
  try {
    res = await fetch(path, {
      method,
      headers: { ...(body ? { 'Content-Type': 'application/json' } : {}), 'x-admin-token': auth.token },
      body: body ? JSON.stringify(body) : undefined,
    });
  } catch {
    throw new Error('网络错误，请检查连接后重试');
  }
  const text = await res.text();
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch { data = text; }
  if (res.status === 401) {
    auth.clear();
    showLogin('口令无效或已更换，请重新登录。');
    throw new ApiError(401, data);
  }
  if (!res.ok) throw new ApiError(res.status, data);
  return data;
}

export const ERROR_TEXT = [
  [/^a rejection needs a note/, '驳回需要填写原因'],
  [/^memo is required/, '请填写备注'],
  [/^reason is required/, '请填写原因'],
  [/^payout_tx_hash is required/, '请填写打款交易哈希'],
  [/^missing confirm_token/, '缺少确认令牌：请重新点击打款并完成二次确认'],
  [/^confirm_token is invalid, expired or already used/, '确认令牌无效或已使用：请重新发起确认'],
  [/^confirm_token does not match this target/, '确认令牌与目标不匹配：请重新发起确认'],
  [/^amount_cents must be/, '金额需要大于 0，单笔不超过 $100,000'],
  [/^unrecognised takedown target/, '无法识别下架对象：请填写 @用户名、t.me 链接或频道 ID'],
  [/^no indexed peer @?(.+)/, (m) => `没有找到已收录的频道 @${m[1]}`],
  [/^pending withdrawal/, '这笔提现已经处理过或不存在'],
  [/^(?:ad campaign|report|blacklist rule) #/, '记录不存在，可能已被删除'],
  [/vector delete failed/, '已从数据库和全文索引删除，但向量库删除失败，请重试一次'],
  [/must be within|must be <=|must be positive/, (m) => `权重超出允许范围：${m.input}`],
  [/^a curation pass is already running/, '重新审核正在进行中，请稍后再试'],
  [/^term too long/, '单个词最多 40 个字'],
  [/^at most \d+ terms/, '每一类最多 2000 个词'],
  [/^a rejection needs a reason/, '拒绝需要填写原因'],
  [/^crawler error: not indexable: bot/, '这是机器人账号，不是频道或群组，已跳过'],
  [/^crawler error: not indexable: user/, '这是个人账号，不是频道或群组，已跳过'],
  [/^crawler error: not indexable: blacklisted/, '这个频道在黑名单里，不会被收录'],
  [/^crawler error: not indexable: needs_mtproto_account/, '私密邀请链接需要先配置协议号才能采集'],
  [/rate limited/, 'Telegram 暂时限流，稍后会自动重试'],
  [/no public Telegram page|preview not available/, '找不到这个公开账号，检查一下用户名'],
];

export function errorMessage(err) {
  if (err instanceof ApiError) {
    const b = err.body;
    if (err.status === 409 && b && b.available_cents != null) {
      return `余额不足：可用 ${money(b.available_cents)}，本次需要 ${money(b.required_cents)}`;
    }
    const raw = b && typeof b === 'object' && b.error ? String(b.error) : '';
    for (const [re, out] of ERROR_TEXT) {
      const m = raw.match(re);
      if (m) return typeof out === 'function' ? out(m) : out;
    }
    return raw || `请求失败（HTTP ${err.status}）`;
  }
  return err?.message || String(err);
}

// ============================================================================
// Toasts (popover="manual" region; errors stay until dismissed)
// ============================================================================

export function announce(message) {
  if (typeof document.ariaNotify === 'function') {
    document.ariaNotify(message);
    return;
  }
  const live = $('#live');
  live.textContent = '';
  requestAnimationFrame(() => { live.textContent = message; });
}

export function toast(message, kind = 'ok') {
  const box = $('#toasts');
  const close = () => {
    const hadFocus = item.contains(document.activeElement);
    item.remove();
    if (!box.children.length) {
      if (box.matches(':popover-open')) box.hidePopover();
      if (hadFocus) $('#main')?.focus();
    } else if (hadFocus) {
      box.querySelector('button')?.focus();
    }
  };
  const item = h('div', { class: `toast ${kind}` },
    h('p', { text: message }),
    h('button', { type: 'button', 'aria-label': '关闭通知', onclick: close, text: '×' }));
  box.append(item);
  if (!box.matches(':popover-open')) box.showPopover();
  announce(kind === 'error' ? `失败：${message}` : message);
  if (kind !== 'error') {
    const arm = () => setTimeout(() => (item.contains(document.activeElement) ? arm() : close()), 5000);
    arm();
  }
}

/** Runs an action from a button: disables it meanwhile and reports failures. */

export async function run(button, fn) {
  if (button) button.disabled = true;
  try {
    await fn();
  } catch (err) {
    if (err.status !== 401) toast(errorMessage(err), 'error');
  } finally {
    if (button?.isConnected) button.disabled = false;
  }
}

// ============================================================================
// Dialogs (native <dialog>, showModal)
// ============================================================================

export let uid = 0;

export const nextId = (prefix) => `${prefix}-${++uid}`;

export function fieldEl(f, scope) {
  const id = `${scope}-${f.name}`;
  if (f.type === 'checkbox') {
    return h('label', { class: 'check', for: id },
      h('input', { type: 'checkbox', id, name: f.name, checked: Boolean(f.value) }), f.label);
  }
  let control;
  if (f.type === 'textarea') {
    control = h('textarea', { id, name: f.name, required: f.required, placeholder: f.placeholder, maxlength: f.maxlength || 500 });
    if (f.value) control.value = f.value;
  } else if (f.type === 'select') {
    control = h('select', { id, name: f.name },
      f.options.map(([v, label]) => h('option', { value: v, selected: v === f.value, text: label })));
  } else {
    control = h('input', {
      id, name: f.name, type: f.type || 'text', required: f.required, placeholder: f.placeholder,
      min: f.min, max: f.max, step: f.step, pattern: f.pattern, inputmode: f.inputmode,
      maxlength: f.maxlength, autocomplete: 'off', value: f.value,
    });
  }
  return h('label', { class: 'field', for: id },
    h('span', { text: f.label }), control, f.help ? h('small', { class: 'help', text: f.help }) : null);
}

/**
 * Opens a modal form. `onSubmit(values)` may throw: the error is shown inside the dialog,
 * which stays open. Resolves with onSubmit's result (or true), or null when dismissed.
 */

export function formDialog({ title, description, summary, fields = [], submitLabel = '确定', tone = 'primary', onSubmit }) {
  return new Promise((resolve) => {
    const id = nextId('dlg');
    const error = h('p', { class: 'dlg-error', role: 'alert' });
    const danger = tone === 'danger';
    const submit = h('button', { type: 'submit', class: danger ? 'btn btn-danger' : 'btn btn-primary', text: submitLabel });
    const fieldEls = fields.map((f) => fieldEl(f, id));
    const dlg = h('dialog', { class: 'dlg', 'aria-labelledby': `${id}-title` });
    // type="button" so Enter in a field submits the form instead of hitting Cancel first.
    const cancel = h('button', { type: 'button', class: 'btn', text: '取消', autofocus: danger || !fields.length, onclick: () => dlg.close('cancel') });
    if (!danger && fields.length) fieldEls[0].querySelector('input, textarea, select')?.setAttribute('autofocus', '');

    let result = null;
    const form = h('form', {
      method: 'dialog',
      onsubmit: async (e) => {
        e.preventDefault();
        error.textContent = '';
        const values = {};
        for (const f of fields) {
          const el = form.elements.namedItem(f.name);
          values[f.name] = f.type === 'checkbox' ? el.checked : el.value.trim();
        }
        const label = submit.textContent;
        submit.disabled = true;
        submit.textContent = '处理中…';
        try {
          result = onSubmit ? await onSubmit(values) : values;
          dlg.close('ok');
        } catch (err) {
          if (err.status === 401) dlg.close('cancel');
          else error.textContent = errorMessage(err);
        } finally {
          submit.disabled = false;
          submit.textContent = label;
        }
      },
    },
    h('h1', { id: `${id}-title`, text: title }),
    description ? h('p', { class: 'desc', text: description }) : null,
    summary ? h('div', { class: 'summary' }, summary) : null,
    fieldEls,
    error,
    h('footer', {}, cancel, submit));

    dlg.append(form);
    dlg.addEventListener('close', () => {
      const ok = dlg.returnValue === 'ok';
      dlg.returnValue = '';
      dlg.remove();
      resolve(ok ? (result ?? true) : null);
    });
    document.body.append(dlg);
    dlg.showModal();
  });
}

export function kv(pairs) {
  return h('dl', { class: 'kv' }, pairs.map(([k, v]) => [h('dt', { text: k }), h('dd', {}, v)]));
}

// ============================================================================
// Building blocks
// ============================================================================

export function enableDragSort(tbody, onReorder) {
  let dragRow = null;
  let startIndex = -1;
  let moved = false;
  let prevSelect = '';
  let ghostTable = null;
  let grabX = 0;
  let grabY = 0;

  const onPointerMove = (e) => {
    if (!dragRow) return;
    if (ghostTable) {
      ghostTable.style.left = `${e.clientX - grabX}px`;
      ghostTable.style.top = `${e.clientY - grabY}px`;
    }
    const el = document.elementFromPoint(e.clientX, e.clientY);
    const target = el && el.closest('tr');
    if (!target || target === dragRow || target.parentElement !== tbody) return;
    const rect = target.getBoundingClientRect();
    const before = e.clientY < rect.top + rect.height / 2;
    tbody.insertBefore(dragRow, before ? target : target.nextSibling);
    moved = true;
  };

  const finish = async () => {
    if (!dragRow) return;
    const row = dragRow;
    dragRow = null;
    row.classList.remove('is-dragging');
    ghostTable?.remove();
    ghostTable = null;
    document.removeEventListener('pointermove', onPointerMove);
    document.removeEventListener('pointerup', finish);
    document.removeEventListener('pointercancel', finish);
    document.body.style.userSelect = prevSelect;
    const endIndex = Array.from(tbody.children).indexOf(row);
    if (!moved || startIndex === endIndex || startIndex < 0) return;
    try {
      await onReorder(startIndex, endIndex);
    } catch (err) {
      toast(`排序保存失败：${errorMessage(err)}`);
      await renderCurrentRoute();
    }
  };

  tbody.addEventListener('pointerdown', (e) => {
    const handle = e.target.closest('.drag-handle');
    if (!handle || e.button !== 0) return;
    e.preventDefault();
    dragRow = handle.closest('tr');
    if (!dragRow) return;
    startIndex = Array.from(tbody.children).indexOf(dragRow);
    moved = false;
    const rect = dragRow.getBoundingClientRect();
    grabX = e.clientX - rect.left;
    grabY = e.clientY - rect.top;
    const ghostRow = dragRow.cloneNode(true);
    ghostRow.classList.remove('is-dragging');
    ghostTable = document.createElement('table');
    ghostTable.className = 'table-modern drag-ghost';
    const ghostBody = document.createElement('tbody');
    ghostBody.append(ghostRow);
    ghostTable.append(ghostBody);
    ghostTable.style.width = `${rect.width}px`;
    ghostTable.style.left = `${rect.left}px`;
    ghostTable.style.top = `${rect.top}px`;
    document.body.append(ghostTable);
    dragRow.classList.add('is-dragging');
    prevSelect = document.body.style.userSelect;
    document.body.style.userSelect = 'none';
    document.addEventListener('pointermove', onPointerMove);
    document.addEventListener('pointerup', finish);
    document.addEventListener('pointercancel', finish);
  });
}

export function dataTable({
  caption, columns, rows, empty = '暂无数据',
  selectable = true, bulkActions = [], sortable = null, dragSort = null, tableClass = '',
}) {
  if (!rows.length) return h('div', { class: 'table-wrap' }, h('p', { class: 'empty', text: empty }));
  const capId = nextId('tbl');
  const selected = new Set();
  const bulkbar = h('div', { class: 'bulkbar', hidden: true });

  const sync = () => {
    tableWrap.querySelectorAll('input.row-pick').forEach((box) => {
      const i = Number(box.dataset.index);
      box.checked = selected.has(i);
      box.closest('tr').classList.toggle('is-selected', selected.has(i));
    });
    bulkbar.hidden = selected.size === 0;
    bulkbar.replaceChildren(
      h('strong', { text: `已选 ${selected.size} 项` }),
      ...bulkActions.map((a) => button(a.label, () => a.run([...selected].map((i) => rows[i])), `btn btn-sm ${a.tone === 'danger' ? 'btn-danger' : ''}`.trim())),
      button('取消选择', () => { selected.clear(); sync(); }, 'btn btn-sm btn-quiet'),
    );
  };

  const allColumns = [
    ...(dragSort ? [{
      label: '排序', class: 'tight drag-col',
      render: () => h('button', {
        type: 'button', class: 'drag-handle', title: '按住拖动排序', 'aria-label': '按住拖动排序',
      }, '⋮⋮'),
    }] : []),
    ...columns,
    ...(sortable ? [{
      label: '排序', class: 'tight',
      render: (row) => {
        const i = rows.indexOf(row);
        return h('div', { class: 'row-actions actions-nowrap' },
          button('↑', async () => sortable.onMove(i, -1), 'btn btn-sm'),
          button('↓', async () => sortable.onMove(i, 1), 'btn btn-sm'));
      },
    }] : []),
  ];
  const head = h('tr', {},
    selectable ? h('th', { class: 'tight pick-col' }, h('input', {
      type: 'checkbox', 'aria-label': '全选',
      onchange: (e) => {
        selected.clear();
        if (e.target.checked) rows.forEach((_, i) => selected.add(i));
        sync();
      },
    })) : null,
    allColumns.map((c) => h('th', {
      scope: 'col',
      class: [c.num ? 'num' : '', c.class || ''].join(' ').trim() || null,
      style: c.width ? { width: c.width } : null,
    }, c.label)));

  const body = rows.map((row, index) => h('tr', { dataset: { index } },
    selectable ? h('td', { class: 'tight' }, h('input', {
      type: 'checkbox', class: 'row-pick', dataset: { index }, 'aria-label': `选择第 ${index + 1} 行`,
      onchange: (e) => { if (e.target.checked) selected.add(index); else selected.delete(index); sync(); },
    })) : null,
    allColumns.map((c) => h('td', { class: [c.num ? 'num' : '', c.class || ''].join(' ').trim() || null, 'data-label': c.label }, c.render(row)))));

  const tbody = h('tbody', {}, body);
  if (dragSort) enableDragSort(tbody, dragSort.onReorder);

  const tableWrap = h('div', { class: 'table-wrap', tabindex: '0', role: 'region', 'aria-labelledby': capId },
    h('table', { class: `table-modern ${tableClass}`.trim() },
      h('caption', { id: capId, class: 'sr-only', text: caption }),
      h('thead', {}, head),
      tbody));
  return selectable ? h('div', { class: 'stack' }, tableWrap, bulkbar) : tableWrap;
}

export function panel(title, body, { hint, actions } = {}) {
  return h('section', { class: 'panel' },
    h('div', { class: 'panel-head' },
      h('div', {}, h('h2', { text: title }), hint ? h('p', { text: hint }) : null),
      actions ? h('div', { class: 'row' }, actions) : null),
    body);
}

export function tile(label, value, hint) {
  return h('div', { class: 'tile' },
    h('span', { class: 'label', text: label }), h('span', { class: 'value', text: value }),
    hint ? h('span', { class: 'hint', text: hint }) : null);
}

// [heartbeat key, label, minutes after which a missing success is worth a look (null: on demand)]

export const JOBS = [
  ['tgcred', 'TGCred 与质量分', 90],
  ['crawler', '采集', 60],
  ['collection', '采集任务调度', 15],
  ['refresh', '定时刷新', 30],
  ['ai_review', 'AI 审核', null],
  ['embedding', '语义向量', null],
  ['rereview', '全量复审', null],
  ['vector_rebuild', '重建语义向量', null],
];

export function ago(iso) {
  if (!iso) return '尚未运行';
  const min = Math.round((Date.now() - new Date(iso).getTime()) / 60000);
  if (min < 1) return '刚刚';
  if (min < 60) return `${min} 分钟前`;
  if (min < 48 * 60) return `${Math.round(min / 60)} 小时前`;
  return `${Math.round(min / 1440)} 天前`;
}

// One background job: when it last succeeded, and its latest error if that is newer.

export function jobTile(label, beat, staleMin) {
  const b = beat || {};
  const lastOk = b.last_ok ? new Date(b.last_ok).getTime() : 0;
  const lastErr = b.last_error_at ? new Date(b.last_error_at).getTime() : 0;
  const failing = lastErr > lastOk;
  const stale = staleMin != null && (!lastOk || Date.now() - lastOk > staleMin * 60000);
  const hint = failing ? `最近出错：${b.last_error || ''}` : (b.detail || '');
  return h('div', { class: `tile${failing || stale ? ' attention' : ''}` },
    h('span', { class: 'label', text: label }),
    h('span', { class: 'value', text: ago(b.last_ok) }),
    hint ? h('span', { class: 'hint wrap-anywhere', text: hint }) : null);
}

export function todoTile(label, count, href, hint) {
  return h('a', { class: `tile${count > 0 ? ' attention' : ''}`, href },
    h('span', { class: 'label', text: label }), h('span', { class: 'value', text: fmtNum(count) }),
    h('span', { class: 'hint', text: hint || (count > 0 ? '去处理' : '没有待处理') }));
}

export function hashFor(id, params = {}) {
  const qs = new URLSearchParams(Object.entries(params).filter(([, v]) => v != null && v !== '')).toString();
  return `#${id}${qs ? `?${qs}` : ''}`;
}

export function filterTabs(sectionId, current, options, label, extra = {}) {
  return h('nav', { class: 'tabs', 'aria-label': label },
    options.map(([value, text]) => h('a', {
      href: hashFor(sectionId, { ...extra, status: value }),
      'aria-current': value === current ? 'true' : null,
      text,
    })));
}

export function uidLink(id) {
  return id == null ? h('span', { class: 'muted', text: '匿名' }) : h('a', { href: hashFor('wallets', { uid: id }), class: 'mono', text: String(id) });
}

export function channelChip(name) {
  const clean = String(name || '').trim().replace(/^@/, '');
  return clean ? h('span', { class: 'chip', text: `@${clean}` }) : h('span', { class: 'muted', text: '—' });
}

export function sourceLink(uid) {
  if (uid == null || uid === '') return h('span', { class: 'muted', text: '—' });
  return uidLink(uid);
}

// Unified 渠道 cell（两行）：上行昵称（站内筛选该渠道），下行 @用户名（外链 t.me）。
// 无昵称时上行回退 @用户名；无用户名时下行回退 UID（同一站内链接展开为两行，无外链）。

export function channelCell(row, onClick) {
  const raw = row && typeof row === 'object' ? row : { channel: row };
  const clean = String(raw.channel || '').trim().replace(/^@/, '');
  if (!clean) return h('span', { class: 'muted', text: '—' });
  const nick = String(raw.channel_name || '').trim();
  const top = nick || `@${clean}`;
  const topEl = onClick
    ? h('a', { href: '#', title: '筛选该渠道', onclick: (e) => { e.preventDefault(); onClick(clean); } }, h('b', { text: top }))
    : h('b', { text: top });
  return h('div', { class: 'cell-main' },
    topEl,
    h('span', { class: 'sub' }, extLink(`https://t.me/${clean}`, `@${clean}`)));
}

// Unified 来源 cell（两行）：上行昵称（站内按 UID 搜索），下行 @用户名（外链 t.me）。
// 无昵称 → 上行 UID；无用户名 → 下行 UID（同一站内链接展开为两行，无外链）。

export function sourceCell(uid, profile, onStation) {
  if (uid == null || uid === '') return h('span', { class: 'muted', text: '—' });
  const p = profile && typeof profile === 'object' ? profile : {};
  const nick = String(p.nickname || '').trim();
  const uname = String(p.username || '').trim().replace(/^@/, '');
  const top = nick || String(uid);
  const topEl = onStation
    ? h('a', { href: '#', title: '按该用户搜索', onclick: (e) => { e.preventDefault(); onStation(uid); } }, h('b', { text: top }))
    : h('b', { text: top });
  if (uname) {
    return h('div', { class: 'cell-main' }, topEl, h('span', { class: 'sub' }, extLink(`https://t.me/${uname}`, `@${uname}`)));
  }
  if (nick) {
    // 无用户名：昵称 + UID 同为一个站内链接，展开为两行，无外链。
    const uidEl = onStation
      ? h('a', { href: '#', class: 'mono', title: '按该用户搜索', onclick: (e) => { e.preventDefault(); onStation(uid); } }, String(uid))
      : h('span', { class: 'mono', text: String(uid) });
    return h('div', { class: 'cell-main' }, topEl, h('span', { class: 'sub' }, uidEl));
  }
  return h('div', { class: 'cell-main' }, topEl);
}

// 标记列：后端统一 marks 结构 [{key, emoji, label}]。

export function markChips(marks) {
  const list = Array.isArray(marks) ? marks.filter((m) => m && m.label) : [];
  if (!list.length) return h('span', { class: 'muted', text: '—' });
  return h('div', { class: 'row' }, list.map((m) => h('span', {
    class: 'chip',
    title: m.label,
    text: `${m.emoji || ''} ${m.label}`.trim(),
  })));
}

// 索引开关：开 = 已索引（indexed），关 = 已隐藏（hidden）。

export function indexSwitch({ indexed, disabled = false, label = '索引开关', onChange }) {
  return switchEl({
    checked: Boolean(indexed),
    disabled,
    label,
    onChange: (next) => onChange(next ? 'indexed' : 'hidden'),
  });
}

export function categoryChips(items) {
  const list = Array.isArray(items) ? items.filter((c) => c && c.name) : [];
  if (!list.length) return h('span', { class: 'muted', text: '未分类' });
  return list.map((c) => h('span', {
    class: 'chip',
    text: `${c.emoji || ''} ${c.name}`.trim(),
  }));
}

export function fmtScore(value) {
  if (value == null || value === '' || Number.isNaN(Number(value))) return '—';
  return Number(value).toFixed(3);
}

export const LIFECYCLE_STATUS = {
  indexed: ['已索引', 'good'],
  hidden: ['已隐藏', ''],
  pending_review: ['待审核', 'warn'],
  pending_rating: ['待评级', 'orange'],
  approved: ['已通过', 'good'],
  rejected: ['未通过', 'bad'],
  human_rejected: ['已驳回', 'bad'],
};

export const USER_STATUS_OPTIONS = [['all', '全部状态'], ['normal', '正常'], ['banned', '封禁']];
// 频道群组 / 内容索引：可见性两态。

export const VISIBILITY_STATUS_OPTIONS = [['all', '全部状态'], ['indexed', '已索引'], ['hidden', '已隐藏']];
// 收录审核：只保留审核流程状态（已通过退出工作台，已下架归可见性）。

export const ADMISSION_STATUS_OPTIONS = [
  ['all', '全部状态'], ['pending_review', '待审核'], ['pending_rating', '待评级'],
  ['rejected', '未通过'], ['human_rejected', '已驳回'],
];

export const RISK_STATUS_OPTIONS = [
  ['all', '全部状态'], ['open', '待处理'], ['resolved', '已下架'],
  ['warned', '已警告'], ['dismissed', '已忽略'],
];

export const RISK_EVENT_STATUS = {
  open: ['待处理', 'warn'],
  resolved: ['已下架', 'bad'],
  warned: ['已警告', 'warn'],
  dismissed: ['已忽略', ''],
};

export function riskStatusChip(status) {
  const [text, tone] = RISK_EVENT_STATUS[status] || [status || '—', ''];
  return h('span', { class: `chip ${tone}`.trim(), text });
}

export function lifecycleChip(status) {
  const [text, tone] = LIFECYCLE_STATUS[status] || [status || '—', ''];
  return h('span', { class: `chip ${tone}`.trim(), text });
}

export function resourceTypeLabel(kind) {
  if (kind === 'channel') return '📣 频道';
  if (kind === 'group') return '👥 群组';
  return LABELS.peerType[kind] || kind || '—';
}

export function resourceTypeChip(kind) {
  return h('span', { class: 'chip', text: resourceTypeLabel(kind) });
}

export function shortLink(url) {
  return String(url || '').replace(/^https?:\/\//i, '').replace(/\/+$/, '');
}

export function contentKindChip(k) {
  const label = LABELS.docKind[k] || k || '';
  return h('span', { class: 'chip', title: label, text: `${KIND_ICONS[k] || ''} ${label}`.trim() });
}

// Unified 类型 cell（两行）：上行 [类型图标] 频道/群组名（站内 → 内容索引该主体），
// 下行 t.me/username 外链。无用户名时下行回退 UID（同一站内链接展开为两行，无外链）。

export function resourceCellView({ kind, title, username, id, titleHref = null }) {
  const clean = String(username || '').replace(/^@/, '');
  const name = title || clean || (id != null ? String(id) : '—');
  const hasId = id != null && id !== '';
  const nameEl = titleHref
    ? h('a', { href: titleHref, title: '查看该频道/群组的内容索引' }, h('b', { text: name }))
    : h('b', { text: name });
  const bottom = clean
    ? extLink(`https://t.me/${clean}`, `t.me/${clean}`)
    : (hasId ? String(id) : '');
  return h('div', { class: 'cell-main' },
    h('div', { class: 'row actions-nowrap' }, resourceTypeChip(kind), nameEl),
    h('span', { class: 'sub' }, bottom));
}

// Unified 内容 cell（两行）：上行 [内容图标] 标题（暂无站内落点），下行 t.me 外链。

export function contentCellView({ kind, title, url, detail = '' }) {
  const name = title || url || '—';
  return h('div', { class: 'cell-main' },
    h('div', { class: 'row actions-nowrap' },
      kind ? contentKindChip(kind) : null,
      h('b', { text: name })),
    url ? h('span', { class: 'sub' }, extLink(url, shortLink(url))) : null,
    detail ? h('span', { class: 'sub clamp wrap-anywhere', text: detail, title: detail }) : null);
}

export function channelSelectOptions(data) {
  return [['all', '全部渠道']].concat(
    (Array.isArray(data.channels) ? data.channels : []).map((ch) => [String(ch), `@${String(ch).replace(/^@/, '')}`]));
}

export function sourceSelectOptions(data) {
  return [['all', '全部来源']].concat(
    (Array.isArray(data.sources) ? data.sources : []).map((uid) => [String(uid), String(uid)]));
}

export function categorySelectOptions(categories) {
  return [['all', '全部分类'], ['none', '未分类']].concat(
    (Array.isArray(categories) ? categories : []).map((c) => [String(c.id), `${c.emoji || ''} ${c.name}`.trim()]));
}

export function searchBar(value, placeholder, onSearch) {
  const input = h('input', { type: 'search', value: value || '', placeholder, 'aria-label': placeholder });
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter') onSearch(input.value.trim()); });
  return [
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), input),
    button('搜索', () => onSearch(input.value.trim()), 'btn btn-sm btn-primary'),
    button('刷新', () => afterMutation(), 'btn btn-sm'),
  ];
}

export function button(text, onclick, cls = 'btn btn-sm') {
  const b = h('button', { type: 'button', class: cls, text });
  b.addEventListener('click', () => run(b, () => onclick(b)));
  return b;
}

export async function afterMutation() {
  refreshCounts();
  await renderCurrentRoute();
}

// ============================================================================
// Chart: daily searches, stacked by found / zero-result
// ============================================================================

export function lastNDays(n) {
  const out = [];
  const now = Date.now();
  for (let i = n - 1; i >= 0; i -= 1) out.push(new Date(now - i * 86400000).toISOString().slice(0, 10));
  return out;
}

export function niceScale(maxValue) {
  if (maxValue <= 0) return { max: 4, step: 1 };
  const raw = maxValue / 4;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = Math.max(1, [1, 2, 5, 10].map((m) => m * mag).find((v) => v >= raw));
  return { max: Math.ceil(maxValue / step) * step, step };
}

/** Column path: square at the baseline, `r`-rounded top corners (r = 0 for a plain block). */

export function colPath(x, y, w, hgt, r) {
  const rr = Math.min(r, w / 2, hgt);
  if (rr <= 0) return `M${x},${y + hgt}V${y}H${x + w}V${y + hgt}Z`;
  return `M${x},${y + hgt}V${y + rr}Q${x},${y} ${x + rr},${y}H${x + w - rr}Q${x + w},${y} ${x + w},${y + rr}V${y + hgt}Z`;
}

export function searchChart(daily, days) {
  const byDay = new Map(daily.map((d) => [d.day, d]));
  const data = lastNDays(days).map((day) => {
    const d = byDay.get(day) || {};
    const total = d.queries || 0;
    const zero = Math.min(total, d.zero_result || 0);
    return { day, total, zero, found: total - zero };
  });
  if (data.every((d) => d.total === 0)) return h('p', { class: 'empty', text: '这段时间还没有搜索记录。' });

  const W = 640;
  const H = 210;
  const M = { l: 44, r: 8, t: 12, b: 28 };
  const pw = W - M.l - M.r;
  const ph = H - M.t - M.b;
  const { max, step } = niceScale(Math.max(...data.map((d) => d.total)));
  const y = (v) => M.t + ph - (v / max) * ph;
  const slot = pw / data.length;
  const bw = Math.min(24, slot * 0.62);
  const GAP = 2;
  const capId = nextId('chart');

  const tip = h('div', { class: 'tooltip', hidden: true });
  const svg = s('svg', { viewBox: `0 0 ${W} ${H}`, 'aria-labelledby': capId });
  for (let v = 0; v <= max; v += step) {
    svg.append(
      s('line', { class: v === 0 ? 'baseline' : 'gridline', x1: M.l, x2: W - M.r, y1: y(v), y2: y(v) }),
      s('text', { class: 'tick', x: M.l - 8, y: y(v) + 4, 'text-anchor': 'end' }, fmtCompact(v)),
    );
  }
  const labelEvery = Math.ceil(data.length / 8);
  const base = y(0);
  data.forEach((d, i) => {
    const x = M.l + i * slot + (slot - bw) / 2;
    const hFound = (d.found / max) * ph;
    const hZero = (d.zero / max) * ph;
    if (d.found > 0) svg.append(s('path', { class: 's1', d: colPath(x, base - hFound, bw, hFound, d.zero > 0 ? 0 : 4) }));
    if (d.zero > 0) {
      // the 2px surface gap is carved out of the upper segment, so the stack height stays true
      const gap = d.found > 0 ? GAP : 0;
      const segH = Math.max(1, hZero - gap);
      svg.append(s('path', { class: 's2', d: colPath(x, base - hFound - gap - segH, bw, segH, 4) }));
    }
    if (i % labelEvery === 0 || i === data.length - 1) {
      svg.append(s('text', { class: 'tick', x: x + bw / 2, y: H - 8, 'text-anchor': 'middle' }, d.day.slice(5)));
    }
    const hit = s('rect', {
      class: 'hit', x: M.l + i * slot, y: M.t, width: slot, height: ph, tabindex: 0,
      'aria-label': `${d.day}：搜索 ${d.total} 次，零结果 ${d.zero} 次`,
    });
    const show = () => {
      tip.replaceChildren(h('b', { text: d.day }), h('br'), `搜索 ${fmtNum(d.total)} 次`, h('br'),
        `零结果 ${fmtNum(d.zero)} 次（${fmtPct(d.zero, d.total)}）`);
      tip.style.left = `${((x + bw / 2) / W) * 100}%`;
      tip.style.top = `${(y(d.total) / H) * 100}%`;
      tip.hidden = false;
    };
    const hide = () => { tip.hidden = true; };
    hit.addEventListener('pointerenter', show);
    hit.addEventListener('focus', show);
    hit.addEventListener('pointerleave', hide);
    hit.addEventListener('blur', hide);
    svg.append(hit);
  });

  return h('figure', {},
    h('figcaption', { id: capId, class: 'sr-only', text: `近 ${days} 天每日搜索次数，按有结果和零结果堆叠` }),
    h('div', { class: 'legend' },
      h('span', {}, h('i', { class: 'k1' }), '有结果'),
      h('span', {}, h('i', { class: 'k2' }), '零结果')),
    h('div', { class: 'chart' }, svg, tip),
    h('details', { class: 'data-table' },
      h('summary', { text: '查看数据表' }),
      dataTable({
        caption: '每日搜索数据',
        rows: [...data].reverse(),
        columns: [
          { label: '日期', render: (d) => d.day },
          { label: '搜索次数', num: true, render: (d) => fmtNum(d.total) },
          { label: '零结果', num: true, render: (d) => fmtNum(d.zero) },
          { label: '零结果率', num: true, render: (d) => fmtPct(d.zero, d.total) },
        ],
      })));
}

export function queryList(items, emptyText) {
  if (!items.length) return h('p', { class: 'empty', text: emptyText });
  return h('ol', { class: 'ranked' }, items.map((q) =>
    h('li', {}, h('span', { class: 'q', text: q.query }), h('span', { class: 'num muted', text: `${fmtNum(q.count)} 次` }))));
}

// ============================================================================
// Sections
// ============================================================================

export const COLLECTION_KINDS = [
  ['all', '全部'], ['channel', '频道'], ['group', '群组'], ['video', '视频'],
  ['photo', '图片'], ['music', '音乐'], ['message', '消息'], ['bot', '机器人'], ['file', '文件'],
];

export const PEER_KINDS = new Set(['all', 'channel', 'group']);

export const KIND_ICONS = {
  channel: '📣', group: '👥', video: '🎬', photo: '🖼️',
  music: '🎧', message: '💬', bot: '🤖', file: '📁',
};

export function infoDot(text) {
  const dot = h('button', { type: 'button', class: 'info-dot', 'aria-label': text, title: text, text: 'i' });
  dot.addEventListener('click', (e) => {
    e.preventDefault();
    e.stopPropagation();
    showTip(dot, text);
  });
  return dot;
}

// 悬浮帮助：鼠标移入/聚焦显示，移出/失焦隐藏（与 infoDot 的点击式提示并存）。

export function helpTip(text) {
  const dot = h('button', { type: 'button', class: 'info-dot', 'aria-label': text, text: 'i' });
  const open = () => showTip(dot, text);
  const close = () => { const t = document.getElementById('ui-tip'); if (t) t.hidden = true; };
  dot.addEventListener('mouseenter', open);
  dot.addEventListener('focus', open);
  dot.addEventListener('mouseleave', close);
  dot.addEventListener('blur', close);
  return dot;
}

export function showTip(anchor, text) {
  let tip = document.getElementById('ui-tip');
  if (!tip) {
    tip = h('div', { id: 'ui-tip', role: 'tooltip', hidden: true });
    document.body.append(tip);
  }
  tip.textContent = text;
  tip.hidden = false;
  const r = anchor.getBoundingClientRect();
  const width = tip.offsetWidth;
  const left = Math.min(window.innerWidth - width - 12, Math.max(12, r.left + r.width / 2 - width / 2));
  tip.style.left = `${left}px`;
  tip.style.top = `${r.bottom + 8}px`;
  clearTimeout(showTip.timer);
  showTip.timer = setTimeout(() => { tip.hidden = true; }, 4000);
}

export function formCard(title, hint, children) {
  const body = Array.isArray(children) ? children : [children];
  return h('section', { class: 'form-card' },
    (title || hint)
      ? h('header', { class: 'form-card-head' },
        title ? h('h3', { text: title }) : null,
        hint ? h('p', { text: hint }) : null)
      : null,
    h('div', { class: 'form-grid' }, body.filter(Boolean)));
}

export function formActions(children) {
  const items = Array.isArray(children) ? children : [children];
  return h('div', { class: 'form-actions' }, items.filter(Boolean));
}

export function kpiRow(items) {
  return h('div', { class: 'kpi-row' }, items.map((it) => {
    const node = it.href ? h('a', { class: 'kpi is-click', href: it.href }) : h('div', { class: 'kpi' });
    node.append(...[
      h('span', { class: 'kpi-label', text: it.label }),
      h('strong', { class: 'kpi-value', text: String(it.value ?? '—') }),
      it.hint ? h('span', { class: 'kpi-hint', text: it.hint }) : null,
    ].filter(Boolean));
    return node;
  }));
}

export function segmented(options, current, onPick, label = '视图') {
  return h('div', { class: 'seg', role: 'tablist', 'aria-label': label }, options.map(([value, text]) => h('button', {
    type: 'button', 'aria-pressed': String(value === current),
    onclick: () => onPick(value),
  }, text)));
}

export function switchEl({ checked, disabled = false, label = '', onChange }) {
  const input = h('input', { type: 'checkbox', checked: Boolean(checked), disabled, 'aria-label': label });
  input.addEventListener('change', async () => {
    const next = input.checked;
    input.disabled = true;
    try {
      await onChange(next);
    } catch (err) {
      input.checked = !next;
      toast(`保存失败：${errorMessage(err)}`);
    } finally {
      input.disabled = false;
    }
  });
  return h('label', { class: 'switch', title: label }, input, h('span', { class: 'track' }));
}

export function openDrawer(title, body, footer = null) {
  closeDrawer();
  const backdrop = h('div', { class: 'drawer-backdrop' });
  backdrop.addEventListener('click', closeDrawer);
  const panel = h('aside', { class: 'drawer', role: 'dialog', 'aria-modal': 'true', 'aria-label': title },
    h('div', { class: 'drawer-head' },
      h('h2', { class: 'drawer-title', text: title }),
      button('关闭', closeDrawer, 'btn btn-sm btn-quiet')),
    h('div', { class: 'drawer-body' }, body),
    footer ? h('div', { class: 'drawer-foot' }, footer) : null);
  document.body.append(backdrop, panel);
  document.addEventListener('keydown', drawerEsc);
  setTimeout(() => panel.querySelector('button')?.focus(), 0);
}

export function drawerEsc(e) { if (e.key === 'Escape') closeDrawer(); }

export function closeDrawer() {
  document.querySelectorAll('.drawer, .drawer-backdrop').forEach((el) => el.remove());
  document.removeEventListener('keydown', drawerEsc);
}

export function drawerSection(title, node) {
  return h('div', { class: 'drawer-section' }, h('h3', { text: title }), node);
}

export const CONTENT_KINDS = [
  ['all', '全部内容'], ['video', '🎬 视频'], ['photo', '🖼️ 图片'],
  ['music', '🎧 音乐'], ['message', '💬 消息'], ['file', '📁 文件'],
];

export const CONTENT_STATUS = VISIBILITY_STATUS_OPTIONS;

export const CONTENT_SOURCES = [
  ['all', '全部类型'], ['channel', '📣 频道'], ['group', '👥 群组'],
];

export function selectMenu({ value, options, onChange, ariaLabel, className = '', width = null }) {
  let current = value;
  const labelOf = (v) => (options.find(([k]) => k === v) || options[0] || ['', ''])[1];
  const btn = h('button', {
    type: 'button', class: `select-menu ${className}`.trim(),
    'aria-haspopup': 'listbox', 'aria-label': ariaLabel,
  });
  if (width) btn.style.width = `${width}px`;

  const paint = () => btn.replaceChildren(
    h('span', { class: 'select-menu-label', text: labelOf(current) }),
    h('span', { class: 'select-menu-chevron', text: '▾' }),
  );
  paint();

  let pop = null;
  const onDoc = (e) => { if (pop && !pop.contains(e.target) && !btn.contains(e.target)) close(); };
  const onEsc = (e) => { if (e.key === 'Escape') close(); };
  function close() {
    pop?.remove();
    pop = null;
    document.removeEventListener('click', onDoc, true);
    document.removeEventListener('keydown', onEsc);
  }
  btn.addEventListener('click', () => {
    if (pop) { close(); return; }
    pop = h('div', { class: 'select-menu-pop', role: 'listbox', 'aria-label': ariaLabel },
      options.map(([v, text]) => h('button', {
        type: 'button', role: 'option',
        class: `select-menu-option${v === current ? ' is-selected' : ''}`,
        'aria-selected': String(v === current),
        onclick: () => {
          current = v;
          paint();
          close();
          onChange(v);
        },
      }, text)));
    document.body.append(pop);
    const r = btn.getBoundingClientRect();
    const w = pop.offsetWidth;
    pop.style.left = `${Math.min(window.innerWidth - w - 8, Math.max(8, r.left))}px`;
    pop.style.top = `${r.bottom + 4}px`;
    pop.style.minWidth = `${r.width}px`;
    document.addEventListener('click', onDoc, true);
    document.addEventListener('keydown', onEsc);
  });
  return btn;
}

export function filterSelect(name, value, options, label, onPick) {
  return selectMenu({ value, options, onChange: onPick, ariaLabel: label, className: 'filter-menu', width: 132 });
}

/* 6-selector toolbars: compact width (132 × 2/3). */

export function filterSelectCompact(name, value, options, label, onPick) {
  return selectMenu({ value, options, onChange: onPick, ariaLabel: label, className: 'filter-menu', width: 88 });
}

export function refreshButton() {
  return button('刷新', async () => { refreshCounts(); await renderCurrentRoute(); });
}

export function updateCounts(finance) {
  for (const el of document.querySelectorAll('.nav [data-count]')) {
    const n = Number(finance[el.dataset.count] || 0);
    el.hidden = n === 0;
    el.replaceChildren(h('span', { class: 'sr-only', text: '，待处理 ' }), fmtNum(n));
  }
}

export async function refreshCounts() {
  try {
    const ov = await api('/api/admin/overview');
    updateCounts(ov.finance);
  } catch { /* the page itself reports errors */ }
}

// ============================================================================
// 热搜管理：热搜榜（词） / 内容分类
// ============================================================================

export function ruleTabs(tab) {
  return segmented([
    ['admission', '收录规则'],
    ['takedown', '下架规则'],
    ['hit', '命中规则'],
  ], tab, (v) => { location.hash = hashFor('rule-center', { tab: v }); }, '规则类型');
}
