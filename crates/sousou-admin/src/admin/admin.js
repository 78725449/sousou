// 运营后台 — single-module operator console.（品牌名由 /api/admin/brand 决定，不硬编码）
//
// Security: everything rendered here can contain crawled, attacker-controlled text
// (channel titles, message bodies, ad creatives, report reasons). The page is served
// with a CSP that enforces Trusted Types, so DOM is only ever built with
// createElement/textContent — never innerHTML — and links pass through safeUrl().

// ============================================================================
// DOM helpers
// ============================================================================

const $ = (sel, root = document) => root.querySelector(sel);

function append(el, children) {
  for (const c of children.flat(Infinity)) {
    if (c == null || c === false) continue;
    el.append(c instanceof Node ? c : String(c));
  }
}

/** Element builder. Props: class, text, style (object), dataset, on* listeners, attributes. */
function h(tag, props = {}, ...children) {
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

const SVG_NS = 'http://www.w3.org/2000/svg';
function s(tag, attrs = {}, ...children) {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) if (v != null) el.setAttribute(k, String(v));
  append(el, children);
  return el;
}

/** Only http(s) URLs become links; anything else (javascript:, data:, garbage) renders as text. */
function safeUrl(raw) {
  try {
    const url = new URL(String(raw), location.origin);
    return url.protocol === 'https:' || url.protocol === 'http:' ? url.href : null;
  } catch {
    return null;
  }
}

function extLink(url, text) {
  const href = safeUrl(url);
  return href
    ? h('a', { href, target: '_blank', rel: 'noopener noreferrer', class: 'wrap-anywhere', text: text ?? url })
    : h('span', { class: 'wrap-anywhere', text: text ?? String(url ?? '') });
}

/** `@name`, `name`, `t.me/name`, `t.me/name/42` -> https://t.me/... ; otherwise null. */
function telegramUrl(target) {
  const t = String(target || '').trim();
  const m = t.match(/^(?:https?:\/\/)?(?:www\.)?(?:t\.me|telegram\.me)\/(?:s\/)?([A-Za-z0-9_]{4,32})(\/\d+)?/) ||
    t.match(/^@?([A-Za-z0-9_]{4,32})$/);
  return m ? `https://t.me/${m[1]}${m[2] || ''}` : null;
}

// ============================================================================
// Formatting
// ============================================================================

const nf = new Intl.NumberFormat('zh-CN');
const compactNf = new Intl.NumberFormat('zh-CN', { notation: 'compact', maximumFractionDigits: 1 });
const dtf = new Intl.DateTimeFormat('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false });
const dtfYear = new Intl.DateTimeFormat('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false });

const fmtNum = (n) => nf.format(Number(n) || 0);
const fmtCompact = (n) => (Math.abs(Number(n) || 0) < 10000 ? fmtNum(n) : compactNf.format(Number(n)));
const fmtPct = (part, whole) => (whole > 0 ? `${((part / whole) * 100).toFixed(1)}%` : '—');

function money(cents) {
  const v = (Number(cents) || 0) / 100;
  return `${v < 0 ? '-' : ''}$${Math.abs(v).toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
}

function signedMoney(cents) {
  return `${cents > 0 ? '+' : ''}${money(cents)}`;
}

function fmtTime(iso) {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  return (d.getFullYear() === new Date().getFullYear() ? dtf : dtfYear).format(d);
}

const time = (iso) => h('time', { datetime: iso || null, text: fmtTime(iso) });
const toCents = (usd) => Math.round(parseFloat(usd) * 100);

const LABELS = {
  placement: { top_keyword: '关键词排名', button_sponsor: '底部按钮', inline_top: '内联置顶', brand: '品牌认证', search_top: '搜索顶部轮播' },
  audit: { pending: ['待审核', 'warn'], approved: ['已通过', 'good'], rejected: ['已驳回', 'bad'] },
  withdrawal: { pending: ['待打款', 'warn'], paid: ['已打款', 'good'], rejected: ['已驳回', 'bad'] },
  report: { open: ['待处理', 'warn'], resolved: ['已下架', 'good'], dismissed: ['已忽略', ''] },
  peer: { indexed: ['已索引', 'good'], hidden: ['已隐藏', ''] },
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
function qualityTier(q) {
  return q >= 0.65 ? 'high' : q >= 0.4 ? 'normal' : q >= 0.2 ? 'low' : 'invalid';
}

function badge(map, key) {
  const entry = map[key] ?? key ?? '—';
  const [text, tone] = Array.isArray(entry) ? entry : [entry, ''];
  return h('span', { class: `badge ${tone}`.trim(), text });
}

// ============================================================================
// Auth & API
// ============================================================================

const TOKEN_KEY = 'sousou_admin_token';
let memoryToken = '';

const auth = {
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
let brandState = { name: '搜搜', latin: 'SouSou', official_channel: '', backup_bot: '', menu_button: '{英文}发现' };

function applyBrandChrome(brand) {
  if (!brand) return;
  brandState = { ...brandState, ...brand };
  const label = $('.brand-text b');
  if (label) label.textContent = brandState.name;
  const { section } = parseRoute();
  if (section) document.title = `${section.label} · ${brandState.name}运营后台`;
}

class ApiError extends Error {
  constructor(status, body) {
    super(typeof body === 'object' && body?.error ? body.error : `HTTP ${status}`);
    this.status = status;
    this.body = body;
  }
}

async function api(path, { method = 'GET', body } = {}) {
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
    renderLogin('口令无效或已更换，请重新登录。');
    throw new ApiError(401, data);
  }
  if (!res.ok) throw new ApiError(res.status, data);
  return data;
}

const ERROR_TEXT = [
  [/^a rejection needs a note/, '驳回需要填写原因'],
  [/^memo is required/, '请填写备注'],
  [/^reason is required/, '请填写原因'],
  [/^payout_tx_hash is required/, '请填写打款交易哈希'],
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

function errorMessage(err) {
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

function announce(message) {
  if (typeof document.ariaNotify === 'function') {
    document.ariaNotify(message);
    return;
  }
  const live = $('#live');
  live.textContent = '';
  requestAnimationFrame(() => { live.textContent = message; });
}

function toast(message, kind = 'ok') {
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
async function run(button, fn) {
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

let uid = 0;
const nextId = (prefix) => `${prefix}-${++uid}`;

function fieldEl(f, scope) {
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
function formDialog({ title, description, summary, fields = [], submitLabel = '确定', tone = 'primary', onSubmit }) {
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

function kv(pairs) {
  return h('dl', { class: 'kv' }, pairs.map(([k, v]) => [h('dt', { text: k }), h('dd', {}, v)]));
}

// ============================================================================
// Building blocks
// ============================================================================

function enableDragSort(tbody, onReorder) {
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
      await renderRoute();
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

function dataTable({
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

function panel(title, body, { hint, actions } = {}) {
  return h('section', { class: 'panel' },
    h('div', { class: 'panel-head' },
      h('div', {}, h('h2', { text: title }), hint ? h('p', { text: hint }) : null),
      actions ? h('div', { class: 'row' }, actions) : null),
    body);
}

function tile(label, value, hint) {
  return h('div', { class: 'tile' },
    h('span', { class: 'label', text: label }), h('span', { class: 'value', text: value }),
    hint ? h('span', { class: 'hint', text: hint }) : null);
}

// [heartbeat key, label, minutes after which a missing success is worth a look (null: on demand)]
const JOBS = [
  ['tgcred', 'TGCred 与质量分', 90],
  ['crawler', '采集', 60],
  ['collection', '采集任务调度', 15],
  ['refresh', '定时刷新', 30],
  ['ai_review', 'AI 审核', null],
  ['embedding', '语义向量', null],
  ['rereview', '全量复审', null],
  ['vector_rebuild', '重建语义向量', null],
];

function ago(iso) {
  if (!iso) return '尚未运行';
  const min = Math.round((Date.now() - new Date(iso).getTime()) / 60000);
  if (min < 1) return '刚刚';
  if (min < 60) return `${min} 分钟前`;
  if (min < 48 * 60) return `${Math.round(min / 60)} 小时前`;
  return `${Math.round(min / 1440)} 天前`;
}

// One background job: when it last succeeded, and its latest error if that is newer.
function jobTile(label, beat, staleMin) {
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

function todoTile(label, count, href, hint) {
  return h('a', { class: `tile${count > 0 ? ' attention' : ''}`, href },
    h('span', { class: 'label', text: label }), h('span', { class: 'value', text: fmtNum(count) }),
    h('span', { class: 'hint', text: hint || (count > 0 ? '去处理' : '没有待处理') }));
}

function hashFor(id, params = {}) {
  const qs = new URLSearchParams(Object.entries(params).filter(([, v]) => v != null && v !== '')).toString();
  return `#${id}${qs ? `?${qs}` : ''}`;
}

function filterTabs(sectionId, current, options, label, extra = {}) {
  return h('nav', { class: 'tabs', 'aria-label': label },
    options.map(([value, text]) => h('a', {
      href: hashFor(sectionId, { ...extra, status: value }),
      'aria-current': value === current ? 'true' : null,
      text,
    })));
}

function uidLink(id) {
  return id == null ? h('span', { class: 'muted', text: '匿名' }) : h('a', { href: hashFor('wallets', { uid: id }), class: 'mono', text: String(id) });
}

function channelChip(name) {
  const clean = String(name || '').trim().replace(/^@/, '');
  return clean ? h('span', { class: 'chip', text: `@${clean}` }) : h('span', { class: 'muted', text: '—' });
}

function sourceLink(uid) {
  if (uid == null || uid === '') return h('span', { class: 'muted', text: '—' });
  return uidLink(uid);
}

// Unified 渠道 cell（两行）：上行昵称（站内筛选该渠道），下行 @用户名（外链 t.me）。
// 无昵称时上行回退 @用户名；无用户名时下行回退 UID（同一站内链接展开为两行，无外链）。
function channelCell(row, onClick) {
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
function sourceCell(uid, profile, onStation) {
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
function markChips(marks) {
  const list = Array.isArray(marks) ? marks.filter((m) => m && m.label) : [];
  if (!list.length) return h('span', { class: 'muted', text: '—' });
  return h('div', { class: 'row' }, list.map((m) => h('span', {
    class: 'chip',
    title: m.label,
    text: `${m.emoji || ''} ${m.label}`.trim(),
  })));
}

// 索引开关：开 = 已索引（indexed），关 = 已隐藏（hidden）。
function indexSwitch({ indexed, disabled = false, label = '索引开关', onChange }) {
  return switchEl({
    checked: Boolean(indexed),
    disabled,
    label,
    onChange: (next) => onChange(next ? 'indexed' : 'hidden'),
  });
}

function categoryChips(items) {
  const list = Array.isArray(items) ? items.filter((c) => c && c.name) : [];
  if (!list.length) return h('span', { class: 'muted', text: '未分类' });
  return list.map((c) => h('span', {
    class: 'chip',
    text: `${c.emoji || ''} ${c.name}`.trim(),
  }));
}

function fmtScore(value) {
  if (value == null || value === '' || Number.isNaN(Number(value))) return '—';
  return Number(value).toFixed(3);
}

const LIFECYCLE_STATUS = {
  indexed: ['已索引', 'good'],
  hidden: ['已隐藏', ''],
  pending_review: ['待审核', 'warn'],
  pending_rating: ['待评级', 'orange'],
  approved: ['已通过', 'good'],
  rejected: ['未通过', 'bad'],
  human_rejected: ['已驳回', 'bad'],
};
const USER_STATUS_OPTIONS = [['all', '全部状态'], ['normal', '正常'], ['banned', '封禁']];
// 频道群组 / 内容索引：可见性两态。
const VISIBILITY_STATUS_OPTIONS = [['all', '全部状态'], ['indexed', '已索引'], ['hidden', '已隐藏']];
// 收录审核：只保留审核流程状态（已通过退出工作台，已下架归可见性）。
const ADMISSION_STATUS_OPTIONS = [
  ['all', '全部状态'], ['pending_review', '待审核'], ['pending_rating', '待评级'],
  ['rejected', '未通过'], ['human_rejected', '已驳回'],
];
const RISK_STATUS_OPTIONS = [
  ['all', '全部状态'], ['open', '待处理'], ['resolved', '已下架'],
  ['warned', '已警告'], ['dismissed', '已忽略'],
];
const RISK_EVENT_STATUS = {
  open: ['待处理', 'warn'],
  resolved: ['已下架', 'bad'],
  warned: ['已警告', 'warn'],
  dismissed: ['已忽略', ''],
};
function riskStatusChip(status) {
  const [text, tone] = RISK_EVENT_STATUS[status] || [status || '—', ''];
  return h('span', { class: `chip ${tone}`.trim(), text });
}

function lifecycleChip(status) {
  const [text, tone] = LIFECYCLE_STATUS[status] || [status || '—', ''];
  return h('span', { class: `chip ${tone}`.trim(), text });
}

function resourceTypeLabel(kind) {
  if (kind === 'channel') return '📣 频道';
  if (kind === 'group') return '👥 群组';
  return LABELS.peerType[kind] || kind || '—';
}

function resourceTypeChip(kind) {
  return h('span', { class: 'chip', text: resourceTypeLabel(kind) });
}

function shortLink(url) {
  return String(url || '').replace(/^https?:\/\//i, '').replace(/\/+$/, '');
}

function contentKindChip(k) {
  const label = LABELS.docKind[k] || k || '';
  return h('span', { class: 'chip', title: label, text: `${KIND_ICONS[k] || ''} ${label}`.trim() });
}

// Unified 类型 cell（两行）：上行 [类型图标] 频道/群组名（站内 → 内容索引该主体），
// 下行 t.me/username 外链。无用户名时下行回退 UID（同一站内链接展开为两行，无外链）。
function resourceCellView({ kind, title, username, id, titleHref = null }) {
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
function contentCellView({ kind, title, url, detail = '' }) {
  const name = title || url || '—';
  return h('div', { class: 'cell-main' },
    h('div', { class: 'row actions-nowrap' },
      kind ? contentKindChip(kind) : null,
      h('b', { text: name })),
    url ? h('span', { class: 'sub' }, extLink(url, shortLink(url))) : null,
    detail ? h('span', { class: 'sub clamp wrap-anywhere', text: detail, title: detail }) : null);
}

function channelSelectOptions(data) {
  return [['all', '全部渠道']].concat(
    (Array.isArray(data.channels) ? data.channels : []).map((ch) => [String(ch), `@${String(ch).replace(/^@/, '')}`]));
}

function sourceSelectOptions(data) {
  return [['all', '全部来源']].concat(
    (Array.isArray(data.sources) ? data.sources : []).map((uid) => [String(uid), String(uid)]));
}

function categorySelectOptions(categories) {
  return [['all', '全部分类'], ['none', '未分类']].concat(
    (Array.isArray(categories) ? categories : []).map((c) => [String(c.id), `${c.emoji || ''} ${c.name}`.trim()]));
}

function searchBar(value, placeholder, onSearch) {
  const input = h('input', { type: 'search', value: value || '', placeholder, 'aria-label': placeholder });
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter') onSearch(input.value.trim()); });
  return [
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), input),
    button('搜索', () => onSearch(input.value.trim()), 'btn btn-sm btn-primary'),
    button('刷新', () => afterMutation(), 'btn btn-sm'),
  ];
}

function button(text, onclick, cls = 'btn btn-sm') {
  const b = h('button', { type: 'button', class: cls, text });
  b.addEventListener('click', () => run(b, () => onclick(b)));
  return b;
}

async function afterMutation() {
  refreshCounts();
  await renderRoute();
}

// ============================================================================
// Chart: daily searches, stacked by found / zero-result
// ============================================================================

function lastNDays(n) {
  const out = [];
  const now = Date.now();
  for (let i = n - 1; i >= 0; i -= 1) out.push(new Date(now - i * 86400000).toISOString().slice(0, 10));
  return out;
}

function niceScale(maxValue) {
  if (maxValue <= 0) return { max: 4, step: 1 };
  const raw = maxValue / 4;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = Math.max(1, [1, 2, 5, 10].map((m) => m * mag).find((v) => v >= raw));
  return { max: Math.ceil(maxValue / step) * step, step };
}

/** Column path: square at the baseline, `r`-rounded top corners (r = 0 for a plain block). */
function colPath(x, y, w, hgt, r) {
  const rr = Math.min(r, w / 2, hgt);
  if (rr <= 0) return `M${x},${y + hgt}V${y}H${x + w}V${y + hgt}Z`;
  return `M${x},${y + hgt}V${y + rr}Q${x},${y} ${x + rr},${y}H${x + w - rr}Q${x + w},${y} ${x + w},${y + rr}V${y + hgt}Z`;
}

function searchChart(daily, days) {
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

function queryList(items, emptyText) {
  if (!items.length) return h('p', { class: 'empty', text: emptyText });
  return h('ol', { class: 'ranked' }, items.map((q) =>
    h('li', {}, h('span', { class: 'q', text: q.query }), h('span', { class: 'num muted', text: `${fmtNum(q.count)} 次` }))));
}

// ============================================================================
// Sections
// ============================================================================

async function renderOverview(params = new URLSearchParams()) {
  const days = [1, 7, 30].includes(Number(params.get('days'))) ? Number(params.get('days')) : 7;
  const [ov, an] = await Promise.all([
    api('/api/admin/overview'),
    api(`/api/admin/analytics?days=${days}&top=50`),
  ]);
  updateCounts(ov.finance);
  const f = ov.finance;
  const m = ov.metrics;
  const ingest = m.ingest || {};
  const ttsSamples = Array.isArray(ingest.recent_time_to_search_ms)
    ? ingest.recent_time_to_search_ms.slice().sort((a, b) => a - b) : [];
  const ttsAvg = ingest.time_to_search_count > 0 ? ingest.time_to_search_sum_ms / ingest.time_to_search_count : null;
  const ttsP95 = ttsSamples.length
    ? ttsSamples[Math.min(ttsSamples.length - 1, Math.ceil(ttsSamples.length * 0.95) - 1)] : null;
  const msLabel = (v) => (v == null ? '—' : `${Math.round(v)} ms`);
  const recentPublishes = Array.isArray(ingest.recent_publishes) ? ingest.recent_publishes.slice(0, 6) : [];
  const publishLockText = m.active_publish_lock
    ? `发布锁：${m.active_publish_lock.owner}` : '发布锁空闲';

  const rangeTabs = h('nav', { class: 'tabs', 'aria-label': '搜索统计时间范围' },
    [[1, '近 1 天'], [7, '近 7 天'], [30, '近 30 天']].map(([d, label]) =>
      h('a', { href: hashFor('overview', { days: d }), 'aria-current': d === days ? 'true' : null, text: label })));

  const qCols = (withAvg) => [
    { label: '搜索词', render: (q) => h('span', { class: 'wrap-anywhere', text: q.query }) },
    { label: '次数', num: true, render: (q) => fmtNum(q.count) },
    withAvg ? { label: '平均结果数', num: true, render: (q) => q.avg_results.toFixed(1) } : null,
  ].filter(Boolean);

  const analyticsSummary = h('div', {},
    h('h2', { class: 'group-title', text: '搜索分析' }),
    h('div', { class: 'tiles' },
      tile('搜索次数', fmtCompact(an.total_queries)),
      tile('搜索用户', fmtCompact(an.unique_users)),
      tile('平均耗时', `${Math.round(an.avg_latency_ms)} ms`),
      tile('零结果率', `${(an.zero_result_rate * 100).toFixed(1)}%`, '越低越好')));

  const analyticsDetails = h('div', {},
    h('div', { class: 'cols section-gap' },
      panel(`近 ${days} 天搜索量`, h('div', { class: 'chart-box' }, searchChart(an.daily, days)), { actions: [rangeTabs] }),
      panel('零结果搜索词', dataTable({
        caption: '零结果搜索词', rows: an.zero_result_queries, columns: qCols(false), empty: '没有零结果搜索。', selectable: false,
      }), { hint: '有需求但索引里没有：优先采集相关频道' })),
    h('div', { class: 'section-gap' }, panel('热门搜索词', dataTable({
      caption: '热门搜索词', rows: an.top_queries, columns: qCols(true), empty: '还没有搜索记录。', selectable: false,
    }))),
    an.by_bot.length > 1 ? h('div', { class: 'section-gap' }, panel('按机器人', dataTable({
      caption: '按机器人统计', rows: an.by_bot, selectable: false,
      columns: [
        { label: '机器人', render: ([bot]) => `@${bot}` },
        { label: '搜索次数', num: true, render: ([, c]) => fmtNum(c) },
        { label: '占比', num: true, render: ([, c]) => fmtPct(c, an.total_queries) },
      ],
    }))) : null);

  const body = h('div', {},
    m.total_documents === 0
      ? h('div', { class: 'callout' },
        h('span', { text: '索引是空的：用户现在搜不到任何内容。先配置渠道或在采集队列添加任务。' }),
        h('a', { class: 'btn btn-primary', href: '#submission-queue', text: '去审核' }))
      : null,
    h('h2', { class: 'group-title', text: '待处理' }),
    h('div', { class: 'tiles' },
      todoTile('待审广告', f.pending_ad_reviews, hashFor('ads-list', { status: 'pending_review' })),
      todoTile('待处理提现', f.pending_withdrawals, hashFor('withdrawals', { status: 'pending' }),
        f.pending_withdrawals > 0 ? `合计 ${money(f.pending_withdrawal_cents)}` : null),
      todoTile('待处理风险', f.open_reports, hashFor('reports', { status: 'open' })),
      todoTile('待审频道', f.pending_peer_reviews || 0, hashFor('submission-queue', { status: 'all' }))),
    analyticsSummary,
    h('h2', { class: 'group-title', text: '资金' }),
    h('div', { class: 'tiles' },
      tile('推广金余额', money(f.total_ad_balance_cents), '广告主尚未消耗的预付款'),
      tile('群主收益余额', money(f.total_earning_balance_cents), '可提现或兑换，属于应付款'),
      tile('累计充值', money(f.total_recharged_cents)),
      tile('今日广告消耗', money(f.ad_spend_today_cents), '按 UTC 自然日')),
    h('h2', { class: 'group-title', text: '内容与流量' }),
    h('div', { class: 'tiles' },
      tile('收录频道 / 群组', fmtCompact(m.total_peers)),
      tile('索引内容', fmtCompact(m.total_documents), `其中视频 ${fmtCompact(m.total_videos)}`),
      tile('待采集任务', fmtCompact(m.queued_crawl_tasks)),
      tile('可用协议号', fmtNum(m.healthy_crawler_accounts)),
      tile('投放中广告', fmtNum(m.active_ad_campaigns))),
    h('h2', { class: 'group-title', text: '采集与发布' }),
    h('div', { class: 'tiles' },
      tile('到达文档', fmtCompact(ingest.docs_received || 0), `已入库 ${fmtCompact(ingest.docs_stored || 0)} · 隐藏 ${fmtCompact(ingest.docs_hidden || 0)}`),
      tile('可搜索文档', fmtCompact(ingest.docs_searchable || 0), `平均耗时 ${msLabel(ttsAvg)} · P95 ${msLabel(ttsP95)}`),
      tile('发布批次', fmtNum(ingest.batches || 0), `失败 ${fmtNum(ingest.failed_batches || 0)} · 进行中 ${fmtNum(ingest.pending_batches || 0)}`),
      tile('最近发布', ingest.last_publish_at ? fmtTime(ingest.last_publish_at) : '—', `世代 #${ingest.last_generation || 0} · ${publishLockText}`),
      tile('采集任务终态', `${fmtNum(m.crawl_indexed || 0)} / ${fmtNum(m.crawl_rejected || 0)} / ${fmtNum(m.crawl_failed || 0)}`, '已收录 / 已拒绝 / 失败')),
    recentPublishes.length ? h('div', { class: 'section-gap' }, panel('最近发布记录', dataTable({
      caption: '最近发布记录', rows: recentPublishes, selectable: false,
      columns: [
        { label: '时间', render: (r) => fmtTime(r.finished_at || r.started_at) },
        { label: '节点', render: (r) => r.owner_node || '—' },
        { label: '世代', num: true, render: (r) => (r.generation ? `#${r.generation}` : '—') },
        { label: '可搜 / 入库', num: true, render: (r) => `${fmtNum(r.searchable_docs || 0)} / ${fmtNum(r.stored_docs || 0)}` },
        { label: '耗时', num: true, render: (r) => msLabel(r.time_to_search_max_ms) },
        { label: '状态', render: (r) => (r.status === 'published' ? '已发布' : r.status === 'preparing' ? '发布中' : '失败') },
      ],
    }), { hint: '采集 → 入库 → 可搜最近几次发布；失败时先看这里再看采集队列。' })) : null,
    h('h2', { class: 'group-title', text: '后台任务' }),
    h('div', { class: 'tiles' }, JOBS.map(([key, label, staleMin]) => jobTile(label, (ov.jobs || {})[key], staleMin))),
    analyticsDetails,
    h('div', { class: 'section-gap' },
      panel('机器人', ov.bots.length
        ? h('ul', { class: 'ranked' }, ov.bots.map((b) => h('li', {},
          extLink(`https://t.me/${b.username}`, `@${b.username}`), h('span', { class: 'muted', text: LABELS.mode[b.mode] || b.mode }))))
        : h('p', { class: 'empty', text: '没有配置机器人 Token。' }))));

  return { body, actions: [refreshButton()] };
}

// ---------------------------------------------------------------------------- ads

// 广告类型与订单状态字典由 /api/admin/ad-options 提供；前端只保留语义色映射。
let AD_SCHEMA = { kinds: [], statuses: [] };
const AD_STATUS_TONE = {
  pending_payment: 'orange', pending_review: 'warn', dispatching: 'orange', delivery_issue: 'bad',
  active: 'good', completed: '', rejected: 'bad', refunded: '',
};
const adKindMeta = (kind) => AD_SCHEMA.kinds.find((k) => k.value === kind) || {};
const adKindLabel = (kind) => adKindMeta(kind).label || kind;
const isExternalAdKind = (kind) => Boolean(adKindMeta(kind).external);
const adOrderStatusLabel = (status) => (AD_SCHEMA.statuses.find((s) => s.value === status) || {}).label || status;
const adOrderStatusBadge = (status) => h('span', {
  class: `badge ${AD_STATUS_TONE[status] || ''}`.trim(), text: adOrderStatusLabel(status),
});
const quoteSourceLabel = (order) => {
  const source = order && order.quote_snapshot && typeof order.quote_snapshot === 'object'
    ? order.quote_snapshot.pricing_source : '';
  if (source === 'rank_price_ladder') return '名次配置';
  if (source === 'base_price') return '基础价';
  return '';
};
function adKindOptions(includeAll = false) {
  const items = AD_SCHEMA.kinds.map((k) => [k.value, k.label]);
  return includeAll ? [['all', '全部类型']].concat(items) : items;
}
function adOrderStatusOptions() {
  return [['all', '全部状态']].concat(AD_SCHEMA.statuses.map((s) => [s.value, s.label]));
}

function parseRankPrices(value, kind) {
  if (kind !== 'keyword_rank') return [];
  const raw = String(value || '').trim();
  if (!raw) return [];
  return raw.split(/[\s,，]+/).filter(Boolean).map(toCents);
}

async function saveAdSlot(slot, values) {
  const external = isExternalAdKind(values.kind);
  const rankPrices = parseRankPrices(values.rank_prices, values.kind);
  if (rankPrices.length && rankPrices.length !== 10) {
    throw new Error('关键词排名名次价格必须恰好填写 10 个（留空则统一使用基础价格）');
  }
  if (rankPrices.some((v) => !Number.isFinite(v) || v < 0)) {
    throw new Error('名次价格必须是不小于 0 的数字');
  }
  const body = {
    id: slot?.id || 0,
    slot_key: slot?.slot_key || '',
    name: values.name,
    kind: values.kind,
    description: values.description || '',
    price_cents: toCents(values.price),
    duration_days: Number(values.duration_days),
    capacity: Number(values.capacity),
    target_chat: external ? (values.target_chat || '') : '',
    revenue_share_bps: Math.round(parseFloat(values.share || '0') * 100),
    rank_prices_cents: rankPrices,
    enabled: Boolean(values.enabled),
  };
  const r = await api('/api/admin/ad-slots', { method: 'POST', body });
  return r.slot;
}

async function renderAdSlots(params) {
  const [schema, data] = await Promise.all([api('/api/admin/ad-options'), api('/api/admin/ad-slots')]);
  AD_SCHEMA = schema || AD_SCHEMA;
  const allSlots = Array.isArray(data.slots) ? data.slots : [];
  const kind = params.get('kind') || 'all';
  const status = params.get('status') || 'all';
  const q = (params.get('q') || '').trim();
  const needle = q.toLowerCase();
  const slots = allSlots.filter((s) => {
    if (kind !== 'all' && s.kind !== kind) return false;
    if (status === 'on' && !s.enabled) return false;
    if (status === 'off' && s.enabled) return false;
    if (needle) {
      const hay = `${s.name} ${s.description || ''} ${s.target_chat || ''} ${adKindLabel(s.kind)} ${money(s.price_cents)}`.toLowerCase();
      if (!hay.includes(needle)) return false;
    }
    return true;
  });
  const go = (patch) => { location.hash = hashFor('ad-slots', { kind, status, q, ...patch }); };

  const openSlotForm = async (slot = null) => {
    const done = await formDialog({
      title: slot ? `编辑广告位「${slot.name}」` : '添加广告位',
      description: '广告位是唯一产品目录：订单会快照这里的价格、时长、容量、目标和分成比例。',
      fields: [
        { name: 'name', label: '名称', required: true, maxlength: 80, value: slot?.name || '' },
        { name: 'kind', label: '类型', type: 'select', value: slot?.kind || 'keyword_rank', options: adKindOptions() },
        { name: 'description', label: '说明', type: 'textarea', maxlength: 500, value: slot?.description || '' },
        { name: 'price', label: '基础价格（USDT）', type: 'number', required: true, min: '0', step: '0.01', value: ((slot?.price_cents || 0) / 100).toFixed(2) },
        { name: 'rank_prices', label: '名次月价（仅关键词排名）', placeholder: '第1名,第2名,…,第10名（USDT）', value: (slot?.rank_prices_cents || []).map((c) => (c / 100).toFixed(2)).join(', '), help: '可选：恰好 10 个 USDT 数值，对应第 1–10 名；留空则 10 个名次统一使用基础价格。' },
        { name: 'duration_days', label: '投放时长（天）', type: 'number', required: true, min: '1', max: '365', step: '1', value: String(slot?.duration_days || 7) },
        { name: 'capacity', label: '同时容量', type: 'number', required: true, min: '1', max: '50', step: '1', value: String(slot?.capacity || 1) },
        { name: 'target_chat', label: '目标群/频道（仅群组置顶/频道广告）', placeholder: '-100… 或 @channel', maxlength: 64, value: slot?.target_chat || '', help: '群组置顶与频道广告启用前必填；搜索类广告留空。' },
        { name: 'share', label: '群主/频道主分成（%）', type: 'number', required: true, min: '0', max: '100', step: '0.01', value: ((slot?.revenue_share_bps || 0) / 100).toFixed(2), help: '仅群组置顶与频道广告订单激活后按该比例分账；留 0 表示不分成。' },
        { name: 'enabled', label: '启用（用户可购买）', type: 'checkbox', value: slot?.enabled ?? false },
      ],
      submitLabel: slot ? '保存' : '添加',
      onSubmit: async (values) => {
        if (isExternalAdKind(values.kind) && !String(values.target_chat || '').trim()) {
          throw new Error('群组置顶/频道广告必须填写目标群 ID 或 @频道名');
        }
        await saveAdSlot(slot, values);
        return true;
      },
    });
    if (done) {
      toast(slot ? `广告位「${slot.name}」已保存` : '广告位已添加');
      await afterMutation();
    }
  };

  const toggleSlot = (slot) => switchEl({
    checked: slot.enabled,
    label: `${slot.name} 启用状态`,
    onChange: async (next) => {
      await saveAdSlot(slot, {
        name: slot.name,
        kind: slot.kind,
        description: slot.description,
        price: (slot.price_cents / 100).toFixed(2),
        rank_prices: (slot.rank_prices_cents || []).map((c) => (c / 100).toFixed(2)).join(', '),
        duration_days: String(slot.duration_days),
        capacity: String(slot.capacity),
        target_chat: slot.target_chat,
        share: (slot.revenue_share_bps / 100).toFixed(2),
        enabled: next,
      });
      toast(next ? `已启用「${slot.name}」` : `已停用「${slot.name}」`);
      await afterMutation();
    },
  });

  const deleteSlot = (slot) => button('删除', async () => {
    const done = await formDialog({
      title: `删除广告位「${slot.name}」？`,
      description: '已有订单历史的广告位不能删除，请改为停用。',
      submitLabel: '删除',
      tone: 'danger',
      onSubmit: () => api(`/api/admin/ad-slots/${slot.id}`, { method: 'DELETE' }),
    });
    if (done) {
      toast(`已删除广告位「${slot.name}」`);
      await afterMutation();
    }
  }, 'btn btn-sm btn-danger');

  const table = dataTable({
    caption: '广告位',
    rows: slots,
    empty: '没有符合条件的广告位。',
    columns: [
      { label: '名称', render: (s) => [h('b', { text: s.name }), s.description ? h('span', { class: 'sub wrap-anywhere', text: s.description }) : null] },
      { label: '类型', render: (s) => h('span', { class: 'chip', text: adKindLabel(s.kind) }) },
      { label: '价格', num: true, render: (s) => s.price_cents > 0 ? money(s.price_cents) : '免费' },
      { label: '时长', num: true, render: (s) => `${s.duration_days} 天` },
      { label: '容量', num: true, render: (s) => String(s.capacity) },
      { label: '目标', render: (s) => isExternalAdKind(s.kind) ? (s.target_chat || h('span', { class: 'muted', text: '未配置' })) : h('span', { class: 'muted', text: '—' }) },
      { label: '分成', num: true, render: (s) => s.revenue_share_bps > 0 ? `${(s.revenue_share_bps / 100).toFixed(2).replace(/\.?0+$/, '')}%` : h('span', { class: 'muted', text: '—' }) },
      { label: '状态', render: toggleSlot },
      { label: '操作', render: (s) => h('div', { class: 'actions' }, button('编辑', () => openSlotForm(s), 'btn btn-sm'), deleteSlot(s)) },
    ],
  });

  const searchInput = h('input', { type: 'search', value: q, placeholder: '广告位名称 / 类型 / 目标', 'aria-label': '搜索广告位' });
  searchInput.addEventListener('keydown', (e) => { if (e.key === 'Enter') go({ q: searchInput.value.trim() }); });
  const toolbar = h('div', { class: 'toolbar' },
    filterSelect('kind', kind, adKindOptions(true), '类型', (v) => go({ kind: v })),
    filterSelect('status', status, [['all', '全部状态'], ['on', '启用'], ['off', '停用']], '状态', (v) => go({ status: v })),
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), searchInput),
    button('搜索', () => go({ q: searchInput.value.trim() }), 'btn btn-sm btn-primary'),
    button('添加', () => openSlotForm(), 'btn btn-sm'),
    refreshButton());
  return { body: h('div', { class: 'stack' }, toolbar, table) };
}

async function renderAdOrders(params) {
  const status = params.get('status') || 'all';
  const kind = params.get('kind') || 'all';
  const q = (params.get('q') || '').trim();
  const query = new URLSearchParams({ limit: '500' });
  if (status !== 'all') query.set('status', status);
  if (kind !== 'all') query.set('kind', kind);
  if (q) query.set('q', q);
  const [schema, orders] = await Promise.all([
    api('/api/admin/ad-options'),
    api(`/api/admin/ad-orders?${query.toString()}`),
  ]);
  AD_SCHEMA = schema || AD_SCHEMA;
  const go = (patch) => { location.hash = hashFor('ads-list', { status, kind, q, ...patch }); };

  const approveOrder = async (order) => {
    const updated = await api(`/api/admin/ad-orders/${order.id}/review`, { method: 'POST', body: { approve: true, note: '' } });
    if (updated.status === 'delivery_issue') {
      toast(`订单 #${order.id} 已通过，自动投放异常：${updated.delivery_error || '请人工处理'}`, 'error');
    } else if (updated.status === 'dispatching') {
      toast(`订单 #${order.id} 已通过，待投放`);
    } else {
      toast(`订单 #${order.id} 已通过并开始投放`);
    }
    await afterMutation();
  };

  const rejectOrder = async (order) => {
    const done = await formDialog({
      title: `驳回广告订单 #${order.id}`,
      description: '驳回后立即全额退回广告主的营销余额。',
      summary: kv([['广告位', order.slot_name], ['标题', order.title], ['退款', money(order.price_cents)]]),
      fields: [{ name: 'note', label: '驳回原因', type: 'textarea', required: true, maxlength: 300, placeholder: '例如：落地页与标题不符' }],
      submitLabel: '驳回',
      tone: 'danger',
      onSubmit: (v) => api(`/api/admin/ad-orders/${order.id}/review`, { method: 'POST', body: { approve: false, note: v.note } }),
    });
    if (done) { toast(`订单 #${order.id} 已驳回并退款`); await afterMutation(); }
  };

  const deliverOrder = async (order) => {
    const done = await formDialog({
      title: `确认投放订单 #${order.id}`,
      description: '用于人工确认外部群组/频道广告已发出；填写 Telegram 消息 ID 便于后续追踪。',
      summary: kv([['目标', order.target_chat || '—'], ['标题', order.title]]),
      fields: [{ name: 'message_id', label: '消息 ID（可选）', type: 'number', min: '1', step: '1', placeholder: '留空表示仅确认投放' }],
      submitLabel: '确认投放',
      onSubmit: (v) => api(`/api/admin/ad-orders/${order.id}/deliver`, {
        method: 'POST', body: { message_id: v.message_id ? Number(v.message_id) : null },
      }),
    });
    if (done) { toast(`订单 #${order.id} 已确认投放`); await afterMutation(); }
  };

  const issueOrder = async (order) => {
    const done = await formDialog({
      title: `标记投放异常 #${order.id}`,
      description: '订单会停留在投放异常，可继续人工确认投放或退款。',
      fields: [{ name: 'error', label: '异常说明', type: 'textarea', required: true, maxlength: 500, value: order.delivery_error || '' }],
      submitLabel: '标记异常',
      tone: 'danger',
      onSubmit: (v) => api(`/api/admin/ad-orders/${order.id}/issue`, { method: 'POST', body: { error: v.error } }),
    });
    if (done) { toast(`订单 #${order.id} 已标记投放异常`); await afterMutation(); }
  };

  const refundOrder = async (order) => {
    const done = await formDialog({
      title: `退款订单 #${order.id}`,
      description: '仅未开始投放的订单可退款；退款原路退回广告主的营销余额。',
      summary: kv([['金额', money(order.price_cents)], ['广告主', `用户 ${order.owner_tg_uid}`]]),
      fields: [{ name: 'note', label: '备注（可选）', type: 'textarea', maxlength: 300 }],
      submitLabel: `退款 ${money(order.price_cents)}`,
      tone: 'danger',
      onSubmit: (v) => api(`/api/admin/ad-orders/${order.id}/refund`, { method: 'POST', body: { note: v.note || '' } }),
    });
    if (done) { toast(`订单 #${order.id} 已退款`); await afterMutation(); }
  };

  const actionsFor = (o) => {
    const out = [];
    if (o.status === 'pending_review') {
      out.push(button('通过', () => approveOrder(o), 'btn btn-sm btn-good'));
      out.push(button('驳回', () => rejectOrder(o), 'btn btn-sm btn-danger'));
    }
    if (isExternalAdKind(o.kind) && (o.status === 'dispatching' || o.status === 'delivery_issue')) {
      out.push(button('确认投放', () => deliverOrder(o), 'btn btn-sm btn-good'));
      out.push(button('标记异常', () => issueOrder(o), 'btn btn-sm btn-warn'));
    }
    if (o.status === 'dispatching' || o.status === 'delivery_issue') {
      out.push(button('退款', () => refundOrder(o), 'btn btn-sm btn-danger'));
    }
    return h('div', { class: 'actions' }, out.length ? out : [h('span', { class: 'muted', text: '—' })]);
  };

  const orderTarget = (o) => {
    const parts = [];
    if (o.keyword) {
      parts.push(h('span', { class: 'chip', text: o.keyword }));
      if (o.rank_position) parts.push(h('span', { class: 'chip', text: `第${o.rank_position}名` }));
      parts.push(h('span', { class: 'sub', text: o.match_mode === 'exact' ? '精确匹配' : '模糊匹配' }));
    } else if (adKindMeta(o.kind).uses_keyword) {
      parts.push(h('span', { class: 'chip', text: '全站' }));
    }
    if (isExternalAdKind(o.kind)) {
      parts.push(h('span', { class: 'sub wrap-anywhere', text: `目标：${o.target_chat || '—'}` }));
    }
    if (o.content) parts.push(h('span', { class: 'sub wrap-anywhere', text: o.content }));
    return parts.length ? parts : [h('span', { class: 'muted', text: '—' })];
  };

  const table = dataTable({
    caption: '广告订单',
    rows: orders,
    empty: status === 'pending_review' ? '没有待审核的广告订单。' : '没有符合条件的广告订单。',
    columns: [
      {
        label: '订单',
        render: (o) => h('div', { class: 'cell-main' },
          h('div', { class: 'row actions-nowrap' }, h('span', { class: 'mono muted', text: `#${o.id}` }), extLink(o.target_url, o.title)),
          h('span', { class: 'sub', text: `${o.slot_name} · ${adKindLabel(o.kind)}` })),
      },
      { label: '广告主', render: (o) => o.owner_tg_uid > 0 ? ['用户 ', uidLink(o.owner_tg_uid)] : '官方' },
      { label: '投放内容', render: (o) => h('div', { class: 'cell-main' }, orderTarget(o)) },
      { label: '金额', num: true, render: (o) => { const source = quoteSourceLabel(o); return [h('b', { text: money(o.price_cents) }), h('span', { class: 'sub', text: `${o.duration_days} 天${source ? ` · ${source}` : ''}` })]; } },
      {
        label: '状态',
        render: (o) => h('div', { class: 'cell-main' },
          adOrderStatusBadge(o.status),
          o.review_note ? h('span', { class: 'sub wrap-anywhere', text: o.review_note }) : null,
          o.delivery_error ? h('span', { class: 'sub wrap-anywhere', text: o.delivery_error }) : null),
      },
      {
        label: '时间',
        render: (o) => h('div', { class: 'cell-main' },
          h('span', { class: 'sub', text: `创建 ${fmtTime(o.created_at)}` }),
          o.starts_at ? h('span', { class: 'sub', text: `${fmtTime(o.starts_at)} → ${fmtTime(o.ends_at)}` }) : null,
          o.delivery_message_id ? h('span', { class: 'sub', text: `消息 #${o.delivery_message_id}` }) : null),
      },
      { label: '操作', render: actionsFor },
    ],
  });

  const searchInput = h('input', { type: 'search', value: q, placeholder: '订单号 / 标题 / 广告主 / 关键词 / 目标', 'aria-label': '搜索广告订单' });
  searchInput.addEventListener('keydown', (e) => { if (e.key === 'Enter') go({ q: searchInput.value.trim() }); });
  const toolbar = h('div', { class: 'toolbar' },
    filterSelect('status', status, adOrderStatusOptions(), '状态', (v) => go({ status: v })),
    filterSelect('kind', kind, adKindOptions(true), '类型', (v) => go({ kind: v })),
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), searchInput),
    button('搜索', () => go({ q: searchInput.value.trim() }), 'btn btn-sm btn-primary'),
    refreshButton());
  return { body: h('div', { class: 'stack' }, toolbar, table) };
}

function brandField(name, label, value, placeholder) {
  return h('label', { class: 'field' },
    h('span', { text: label }),
    h('input', { type: 'text', name, value: value || '', placeholder, autocomplete: 'off' }));
}

// ---------------------------------------------------------------------------- withdrawals

async function renderWithdrawals(params) {
  const status = params.get('status') || 'pending';
  const list = await api(`/api/admin/withdrawals?status=${encodeURIComponent(status)}&limit=200`);

  const copy = (text) => button('复制', async () => {
    await navigator.clipboard.writeText(text);
    toast('已复制收款地址');
  }, 'btn btn-sm btn-quiet');

  const summaryOf = (w) => kv([
    ['金额', h('b', { text: money(w.amount_cents) })],
    ['网络', w.chain === 'TRC20' ? 'USDT-TRC20' : 'TON'],
    ['收款地址', h('code', { class: 'wrap-anywhere', text: w.address })],
    ['用户', String(w.tg_user_id)],
  ]);

  const actionsFor = (w) => (w.status !== 'pending' ? h('span', { class: 'muted', text: '—' }) : h('div', { class: 'actions' },
    button('标记已打款', async () => {
      const done = await formDialog({
        title: `确认提现 #${w.id} 已打款`,
        description: '先在钱包里完成转账，再填写链上交易哈希。标记后无法撤回。',
        summary: summaryOf(w),
        fields: [{ name: 'hash', label: '打款交易哈希', required: true, maxlength: 200, placeholder: '链上 tx hash' }],
        submitLabel: '确认已打款',
        onSubmit: (v) => api(`/api/admin/withdrawals/${w.id}/paid`, { method: 'POST', body: { payout_tx_hash: v.hash } }),
      });
      if (done) { toast(`提现 #${w.id} 已标记为已打款`); await afterMutation(); }
    }, 'btn btn-sm btn-primary'),
    button('驳回', async () => {
      const done = await formDialog({
        title: `驳回提现 #${w.id}`,
        description: `冻结的 ${money(w.amount_cents)} 会退回该用户的群收益余额。`,
        summary: summaryOf(w),
        fields: [{ name: 'reason', label: '驳回原因', type: 'textarea', required: true, placeholder: '例如：地址网络与所选链不符' }],
        submitLabel: '驳回并退回',
        tone: 'danger',
        onSubmit: (v) => api(`/api/admin/withdrawals/${w.id}/reject`, { method: 'POST', body: { reason: v.reason } }),
      });
      if (done) { toast(`提现 #${w.id} 已驳回，${money(w.amount_cents)} 已退回`); await afterMutation(); }
    })));

  const total = list.filter((w) => w.status === 'pending').reduce((acc, w) => acc + w.amount_cents, 0);
  return {
    actions: [refreshButton()],
    body: h('div', { class: 'stack' },
      h('div', { class: 'row' },
        filterTabs('withdrawals', status, [['pending', '待打款'], ['paid', '已打款'], ['rejected', '已驳回'], ['all', '全部']], '按状态筛选'),
        status === 'pending' && list.length ? h('span', { class: 'muted', text: `共 ${list.length} 笔，合计 ${money(total)}` }) : null),
      dataTable({
        caption: '提现申请',
        rows: list,
        empty: status === 'pending' ? '没有待处理的提现。' : '没有符合条件的提现记录。',
        columns: [
          { label: '申请', render: (w) => [h('span', { class: 'mono', text: `#${w.id}` }), h('span', { class: 'sub' }, time(w.created_at))] },
          { label: '用户', render: (w) => uidLink(w.tg_user_id) },
          { label: '金额', num: true, render: (w) => h('b', { text: money(w.amount_cents) }) },
          {
            label: '收款',
            render: (w) => [h('span', { class: 'chip', text: w.chain }), h('code', { class: 'wrap-anywhere', text: ` ${w.address} ` }), copy(w.address)],
          },
          {
            label: '状态',
            render: (w) => [badge(LABELS.withdrawal, w.status),
              w.payout_tx_hash ? h('span', { class: 'sub mono wrap-anywhere', text: w.payout_tx_hash }) : null,
              w.reject_reason ? h('span', { class: 'sub wrap-anywhere', text: w.reject_reason }) : null,
              w.processed_at ? h('span', { class: 'sub' }, '处理于 ', time(w.processed_at)) : null],
          },
          { label: '操作', render: actionsFor },
        ],
      })),
  };
}

// ---------------------------------------------------------------------------- reports

async function renderReports(params) {
  const status = params.get('status') || 'open';
  const channel = params.get('channel') || 'all';
  const source = params.get('source') || 'all';
  const kind = params.get('kind') || 'all';
  const content = params.get('content') || 'all';
  const category = params.get('category') || 'all';
  const q = params.get('q') || '';
  const qs = new URLSearchParams({ status, channel, source, kind, content, category, q, limit: '300' });
  const data = await api(`/api/admin/reports?${qs.toString()}`);
  const events = Array.isArray(data.items) ? data.items : [];
  const categories = Array.isArray(data.categories) ? data.categories : [];

  const go = (patch) => {
    location.hash = hashFor('reports', {
      status, channel, source, kind, content, category, q: q || null, ...patch,
    });
  };

  const targetSummary = (r) => `${r.content_title || r.target || '—'}${r.content_url && r.content_url !== r.content_title ? `\n${r.content_url}` : ''}`;

  const takedownEvent = (r) => button('下架', async () => {
    const res = await formDialog({
      title: `下架风险事件 #${r.id}`,
      description: '会从数据库、全文索引和向量库删除对应对象（或这一条消息），并标记为已拉黑。',
      summary: kv([['对象', targetSummary(r)], ['原因', r.reason || '—']]),
      fields: [
        { name: 'note', label: '处理备注', placeholder: '可选' },
        { name: 'blacklist', label: '同时加入黑名单，以后不再收录', type: 'checkbox', value: true },
      ],
      submitLabel: '下架',
      tone: 'danger',
      onSubmit: (v) => api(`/api/admin/reports/${r.id}/resolve`, {
        method: 'POST', body: { action: 'takedown', note: v.note, blacklist: v.blacklist },
      }),
    });
    if (res) {
      toast(`已下架，删除 ${fmtNum(res.takedown?.removed_documents ?? 0)} 条索引`);
      await afterMutation();
    }
  }, 'btn btn-sm btn-danger');

  const warnEvent = (r) => button('警告', async () => {
    const done = await formDialog({
      title: `警告风险事件 #${r.id}`,
      description: '标记为已警告，并记录警告说明。',
      summary: kv([['对象', targetSummary(r)], ['原因', r.reason || '—']]),
      fields: [{ name: 'note', label: '警告说明', type: 'textarea', placeholder: '可选，例如：请在 24 小时内整改' }],
      submitLabel: '警告',
      onSubmit: (v) => api(`/api/admin/reports/${r.id}/resolve`, {
        method: 'POST', body: { action: 'warn', note: v.note },
      }),
    });
    if (done !== null) { toast(`事件 #${r.id} 已警告`); await afterMutation(); }
  }, 'btn btn-sm btn-warn');

  const dismissEvent = (r) => button('忽略', async () => {
    const done = await formDialog({
      title: `忽略风险事件 #${r.id}`,
      description: '标记为已忽略，不再出现在待处理列表。',
      summary: kv([['对象', targetSummary(r)], ['原因', r.reason || '—']]),
      fields: [{ name: 'note', label: '备注', placeholder: '可选，例如：内容合规' }],
      submitLabel: '忽略',
      onSubmit: (v) => api(`/api/admin/reports/${r.id}/resolve`, {
        method: 'POST', body: { action: 'dismiss', note: v.note },
      }),
    });
    if (done !== null) { toast(`事件 #${r.id} 已忽略`); await afterMutation(); }
  }, 'btn btn-sm btn-good');

  const typeCell = (r) => resourceCellView({
    kind: r.resource_kind,
    title: r.resource_title,
    username: r.resource_username,
    id: r.resource_id,
  });

  const contentCell = (r) => (r.content_kind
    ? contentCellView({
      kind: r.content_kind,
      title: r.content_title,
      url: r.content_url || r.target,
    })
    : h('span', { class: 'muted', text: '—' }));

  const statusCell = (r) => [
    riskStatusChip(r.status),
    r.resolution ? h('span', { class: 'sub clamp wrap-anywhere', text: r.resolution, title: r.resolution }) : null,
  ];

  const columns = [
    { label: '渠道', render: (r) => channelCell(r) },
    { label: '来源', render: (r) => sourceCell(r.submitted_by, r.source_profile) },
    { label: '类型', render: typeCell },
    { label: '内容', render: contentCell },
    { label: '状态', render: statusCell },
    { label: '原因', render: (r) => h('span', { class: 'wrap-anywhere', text: r.reason || '—' }) },
    {
      label: '操作',
      render: (r) => (r.status !== 'open'
        ? h('span', { class: 'muted', text: '—' })
        : h('div', { class: 'row actions-nowrap' }, takedownEvent(r), warnEvent(r), dismissEvent(r))),
    },
  ];

  const toolbar = h('div', { class: 'toolbar list-toolbar' },
    filterSelectCompact('channel', channel, channelSelectOptions(data), '渠道', (v) => go({ channel: v })),
    filterSelectCompact('source', source, sourceSelectOptions(data), '来源', (v) => go({ source: v })),
    filterSelectCompact('kind', kind, CONTENT_SOURCES, '类型', (v) => go({ kind: v })),
    filterSelectCompact('content', content, CONTENT_KINDS, '内容', (v) => go({ content: v })),
    filterSelectCompact('status', status, RISK_STATUS_OPTIONS, '状态', (v) => go({ status: v })),
    ...searchBar(q, '机器人 / 用户 / 频道 / 群组 / 内容（名称或 ID）', (val) => go({ q: val })));

  const table = dataTable({
    caption: '处置风险',
    rows: events,
    columns,
    empty: '当前筛选条件下没有风险事件。',
  });

  return { body: h('div', { class: 'stack' }, toolbar, table), actions: [] };
}

// ---------------------------------------------------------------------------- wallets

function txColumns(withUser) {
  return [
    { label: '时间', render: (t) => time(t.created_at) },
    withUser ? { label: '用户', render: (t) => uidLink(t.tg_user_id) } : null,
    { label: '类型', render: (t) => LABELS.txKind[t.tx_kind] || t.tx_kind },
    { label: '账户', render: (t) => LABELS.balance[t.balance_kind] || t.balance_kind },
    { label: '金额', num: true, render: (t) => h('span', { class: t.amount_cents >= 0 ? 'pos' : 'neg', text: signedMoney(t.amount_cents) }) },
    { label: '备注', render: (t) => [h('span', { class: 'wrap-anywhere', text: t.memo || '—' }), h('span', { class: 'sub mono wrap-anywhere', text: t.tx_id })] },
  ].filter(Boolean);
}

function adjustWallet(uidValue, balance, wallet) {
  const requestId = crypto.randomUUID(); // one id per dialog: a double submit applies once
  const current = balance === 'ad' ? wallet.ad_balance_cents : wallet.earning_balance_cents;
  return formDialog({
    title: `调整${LABELS.balance[balance]}`,
    description: balance === 'ad'
      ? '增加推广金相当于线下收款后手动充值，会计入累计充值。'
      : '直接调整群主收益余额。正常情况下收益来自群 UV 分成，请写清原因。',
    summary: kv([['用户', String(uidValue)], [`当前${LABELS.balance[balance]}`, h('b', { text: money(current) })]]),
    fields: [
      { name: 'direction', label: '方向', type: 'select', value: 'credit', options: [['credit', '增加'], ['debit', '扣减']] },
      { name: 'amount', label: '金额（美元）', type: 'number', required: true, min: '0.01', step: '0.01', max: '100000' },
      { name: 'memo', label: '备注', required: true, maxlength: 200, placeholder: '例如：线下 USDT 转账 tx…' },
    ],
    submitLabel: '确认调整',
    onSubmit: (v) => api(`/api/admin/wallets/${uidValue}/adjust`, {
      method: 'POST',
      body: {
        balance,
        amount_cents: (v.direction === 'debit' ? -1 : 1) * toCents(v.amount),
        memo: v.memo,
        request_id: requestId,
      },
    }),
  });
}

async function renderUserList(params) {
  const sort = params.get('sort') || 'balance_desc';
  const channel = params.get('channel') || 'all';
  const status = params.get('status') || 'all';
  const q = params.get('q') || '';
  const qs = new URLSearchParams({ sort, channel, status, q, limit: '300' });
  const data = await api('/api/admin/users?' + qs.toString());
  const users = Array.isArray(data.users) ? data.users : [];
  const channels = Array.isArray(data.channels) ? data.channels : [];
  const nextSort = sort === 'balance_desc' ? 'balance_asc' : 'balance_desc';
  const balanceLabel = h('a', {
    class: 'sort-link', href: hashFor('user-list', { sort: nextSort, channel, status, q: q || null }),
    title: '点击切换余额排序',
  }, sort === 'balance_desc' ? '当前余额 ↓' : '当前余额 ↑');
  const go = (patch) => {
    location.hash = hashFor('user-list', {
      sort, channel, status, q: q || null, ...patch,
    });
  };

  const setBan = async (u) => {
    if (u.banned) {
      const res = await api(`/api/admin/users/${u.tg_user_id}/ban`, {
        method: 'POST', body: { banned: false, reason: '' },
      });
      if (res) { toast('已解除'); await afterMutation(); }
      return;
    }
    const done = await formDialog({
      title: `封禁用户 ${u.tg_user_id}？`,
      description: '封禁原因会记录在用户列表。',
      fields: [{ name: 'reason', label: '原因', required: true, maxlength: 200 }],
      submitLabel: '确认封禁', tone: 'danger',
      onSubmit: (v) => api(`/api/admin/users/${u.tg_user_id}/ban`, {
        method: 'POST', body: { banned: true, reason: v.reason },
      }),
    });
    if (done !== null) { toast('已封禁'); await afterMutation(); }
  };

  const columns = [
    { label: '渠道', render: (u) => channelCell(u) },
    { label: '来源', render: (u) => sourceCell(u.tg_user_id, u.profile, (uid) => go({ q: String(uid) })) },
    {
      label: '频道/群组/bot',
      num: true,
      render: (u) => {
        const link = (kind, count) => {
          const n = fmtNum(count || 0);
          if (!count) return h('span', { class: 'muted', text: n });
          return h('a', {
            href: kind === 'bot'
              ? hashFor('cloned-bots', { source: u.tg_user_id })
              : hashFor('collection', { source: u.tg_user_id, kind }),
            title: kind === 'channel' ? '该用户的频道（收录管理）' : kind === 'group' ? '该用户的群组（收录管理）' : '该用户克隆的 BOT',
            text: n,
          });
        };
        return h('span', { class: 'row' },
          link('channel', u.channel_count), h('span', { class: 'muted', text: '/' }),
          link('group', u.group_count), h('span', { class: 'muted', text: '/' }),
          link('bot', u.bot_count));
      },
    },
    {
      label: '状态',
      render: (u) => (u.banned
        ? h('span', { class: 'chip bad', text: '封禁', title: u.ban_reason || undefined })
        : h('span', { class: 'chip good', text: '正常' })),
    },
    {
      label: '近期搜索',
      render: (u) => (u.recent_queries || []).length
        ? u.recent_queries.map((query) => h('span', { class: 'chip', text: query }))
        : h('span', { class: 'muted', text: '—' }),
    },
    { label: '广告', num: true, render: (u) => fmtNum(u.ad_count) },
    { label: '推广金', num: true, render: (u) => money(u.ad_balance_cents) },
    { label: '群收益', num: true, render: (u) => money(u.earning_balance_cents) },
    { label: '累计收益', num: true, render: (u) => money(u.total_earned_cents) },
    { label: '累计充值', num: true, render: (u) => money(u.total_recharged_cents) },
    { label: balanceLabel, num: true, render: (u) => h('b', { text: money(u.total_balance_cents) }) },
    {
      label: '操作',
      render: (u) => h('div', { class: 'row actions-nowrap' },
        button(u.banned ? '解除' : '封禁', () => setBan(u), u.banned ? 'btn btn-sm' : 'btn btn-sm btn-danger')),
    },
  ];

  const toolbar = h('div', { class: 'toolbar list-toolbar' },
    filterSelect('channel', channel, channelSelectOptions(data), '渠道', (v) => go({ channel: v })),
    filterSelect('status', status, USER_STATUS_OPTIONS, '状态', (v) => go({ status: v })),
    ...searchBar(q, '来源 ID / 渠道', (val) => go({ q: val })));

  const table = dataTable({
    caption: '用户列表', rows: users, columns,
    empty: '没有符合条件的用户。',
  });
  return { body: h('div', { class: 'stack' }, toolbar, table), actions: [] };
}

async function renderWallets(params) {
  const uidParam = (params.get('uid') || '').trim();
  const lookup = h('input', { type: 'text', name: 'uid', inputmode: 'numeric', pattern: '-?\\d+', required: true, placeholder: 'Telegram 用户 ID', value: uidParam, class: 'grow', 'aria-label': '用户 ID' });
  const lookupForm = h('form', { class: 'toolbar', onsubmit: (e) => { e.preventDefault(); location.hash = hashFor('wallets', { uid: lookup.value.trim() }); } },
    lookup, h('button', { type: 'submit', class: 'btn btn-primary', text: '查询' }));

  const [top, recent, detail] = await Promise.all([
    api('/api/admin/wallets?limit=100'),
    api('/api/admin/transactions?limit=50'),
    /^-?\d+$/.test(uidParam) ? api(`/api/admin/wallets/${uidParam}`) : Promise.resolve(null),
  ]);

  let detailPanel = null;
  if (detail) {
    const w = detail.wallet;
    const adjustButton = (balance) => button(`调整${LABELS.balance[balance]}`, async () => {
      const res = await adjustWallet(uidParam, balance, w);
      if (res) { toast(`已调整用户 ${uidParam} 的${LABELS.balance[balance]}`); await afterMutation(); }
    });
    detailPanel = panel(`用户 ${uidParam}`, h('div', { class: 'stack' },
      h('div', { class: 'balances' },
        tile('推广金', money(w.ad_balance_cents)),
        tile('群收益', money(w.earning_balance_cents)),
        tile('累计充值', money(w.total_recharged_cents)),
        tile('累计收益', money(w.total_earned_cents))),
      h('h3', { class: 'group-title', text: '流水' }),
      dataTable({ caption: '用户流水', rows: detail.transactions, columns: txColumns(false), empty: '还没有流水。' }),
      detail.withdrawals.length ? [
        h('h3', { class: 'group-title', text: '提现记录' }),
        dataTable({
          caption: '用户提现记录',
          rows: detail.withdrawals,
          columns: [
            { label: '申请', render: (x) => [h('span', { class: 'mono', text: `#${x.id}` }), h('span', { class: 'sub' }, time(x.created_at))] },
            { label: '金额', num: true, render: (x) => money(x.amount_cents) },
            { label: '收款', render: (x) => h('code', { class: 'wrap-anywhere', text: `${x.chain} ${x.address}` }) },
            { label: '状态', render: (x) => badge(LABELS.withdrawal, x.status) },
          ],
        }),
      ] : null),
    { actions: [adjustButton('ad'), adjustButton('earning')] });
  }

  return {
    body: h('div', {},
      panel('查询用户', lookupForm),
      detailPanel,
      h('div', { class: 'cols section-gap' },
        panel('余额排行', dataTable({
          caption: '余额排行',
          rows: top,
          empty: '还没有钱包。',
          columns: [
            { label: '用户', render: (w) => uidLink(w.tg_user_id) },
            { label: '推广金', num: true, render: (w) => money(w.ad_balance_cents) },
            { label: '群收益', num: true, render: (w) => money(w.earning_balance_cents) },
            { label: '累计充值', num: true, render: (w) => money(w.total_recharged_cents) },
          ],
        })),
        panel('最近流水', dataTable({ caption: '最近流水', rows: recent, columns: txColumns(true), empty: '还没有流水。' })))),
  };
}

// ---------------------------------------------------------------------------- content

async function takedownDialog({ target, reason = '', title = '下架内容', presetBlacklist = true }) {
  return formDialog({
    title,
    description: '从数据库、全文索引和向量库删除内容：频道会连同全部已索引消息一起删除并拉黑；t.me/频道/消息ID 只删这一条。没收录过的 @用户名 会被提前拉黑。',
    summary: kv([['对象', telegramUrl(target) ? extLink(telegramUrl(target), target) : h('span', { class: 'wrap-anywhere', text: target })]]),
    fields: [
      { name: 'reason', label: '原因', required: true, value: reason, maxlength: 200, placeholder: '例如：涉诈、侵权投诉' },
      { name: 'blacklist', label: '同时加入黑名单，以后不再收录', type: 'checkbox', value: presetBlacklist },
    ],
    submitLabel: '下架',
    tone: 'danger',
    onSubmit: (v) => api('/api/admin/takedown', { method: 'POST', body: { target, reason: v.reason, blacklist: v.blacklist } }),
  });
}

function takedownSummary(res) {
  if (res.scope === 'username_rule') return `@${res.username} 还没被收录，已提前拉黑`;
  if (res.scope === 'message') return `已删除消息 ${res.doc_id}`;
  return `已下架，删除 ${fmtNum(res.removed_documents)} 条索引`;
}

async function renderContent(params, nav = {}) {
  const routeSection = nav.section || 'content';
  const routeExtra = nav.extra || {};
  const q = params.get('q') || '';
  const status = params.get('status') || 'all';
  const offset = Math.max(0, parseInt(params.get('offset') || '0', 10) || 0);
  const LIMIT = 50;
  const [peers, rules] = await Promise.all([
    api(`/api/admin/peers?${new URLSearchParams({ q, status, limit: String(LIMIT), offset: String(offset) })}`),
    api('/api/blacklist'),
  ]);

  const target = h('input', { type: 'text', name: 'target', required: true, class: 'grow', placeholder: '@频道用户名、t.me 链接、t.me/频道/消息ID 或频道 ID', 'aria-label': '下架对象' });
  const submitTakedown = async () => {
    const value = target.value.trim();
    if (!value) return;
    const res = await takedownDialog({ target: value });
    if (res) { toast(takedownSummary(res)); target.value = ''; await afterMutation(); }
  };
  const takedownForm = h('form', {
    class: 'toolbar',
    onsubmit: async (e) => {
      e.preventDefault();
      await submitTakedown();
    },
  }, target, h('button', { type: 'submit', class: 'btn btn-danger', text: '下架…' }));

  const qInput = h('input', { type: 'search', name: 'q', value: q, class: 'grow', placeholder: '频道名、用户名或 ID', 'aria-label': '搜索频道' });
  const statusSelect = h('select', { name: 'status', 'aria-label': '状态' },
    [['all', '全部状态'], ['indexed', '已索引'], ['hidden', '已隐藏']]
      .map(([v, l]) => h('option', { value: v, selected: v === status, text: l })));
  const searchForm = h('form', {
    class: 'toolbar',
    onsubmit: (e) => { e.preventDefault(); location.hash = hashFor(routeSection, { ...routeExtra, q: qInput.value.trim(), status: statusSelect.value }); },
  }, qInput, statusSelect, h('button', { type: 'submit', class: 'btn', text: '搜索' }));

  const peerTable = dataTable({
    caption: '已收录频道',
    rows: peers,
    empty: q ? '没有匹配的频道。' : '还没有收录任何频道。',
    columns: [
      {
        label: '频道',
        render: (p) => [
          p.username ? extLink(`https://t.me/${p.username}`, p.title) : h('span', { class: 'wrap-anywhere', text: p.title }),
          h('span', { class: 'sub mono', text: p.username ? `@${p.username}` : `ID ${p.id}` }),
        ],
      },
      { label: '类型', render: (p) => LABELS.peerType[p.peer_type] || p.peer_type },
      { label: '成员', num: true, render: (p) => fmtCompact(p.member_count) },
      { label: 'TGCred', num: true, render: (p) => Number(p.tgcred_score || 0).toFixed(2) },
      {
        label: '质量',
        render: (p) => {
          const q = Number(p.quality_score ?? 0.5);
          return [badge(LABELS.quality, qualityTier(q)), h('span', { class: 'sub mono', text: q.toFixed(2) })];
        },
      },
      {
        label: '标记',
        render: (p) => [p.is_nsfw ? h('span', { class: 'chip', text: '成人' }) : null,
          p.impersonation_risk ? h('span', { class: 'badge bad', text: '疑似高仿刷量' }) : null,
          !p.is_nsfw && !p.impersonation_risk ? h('span', { class: 'muted', text: '—' }) : null],
      },
      { label: '状态', render: (p) => badge(LABELS.peer, p.status) },
      {
        label: '审核',
        render: (p) => (p.review
          ? [badge(LABELS.verdict, p.review.verdict),
            h('span', { class: 'sub', text: `${LABELS.reviewSource[p.review.source] || p.review.source}${p.review.reason_code ? ' · ' + (LABELS.reason[p.review.reason_code] || p.review.reason_code) : ''}` }),
            p.review.note ? h('span', { class: 'sub clamp wrap-anywhere', text: p.review.note, title: p.review.note }) : null]
          : h('span', { class: 'muted', text: '—' })),
      },
      { label: '已索引', num: true, render: (p) => fmtNum(p.doc_count) },
      { label: '更新', render: (p) => time(p.updated_at) },
      {
        label: '操作',
        render: (p) => {
          if (p.status === 'pending') {
            return h('div', { class: 'actions' },
              button('通过', async () => {
                await api(`/api/admin/peers/${p.id}/review`, { method: 'POST', body: { approve: true, note: '' } });
                toast(`「${p.title}」已通过，开始收录并扩散`);
                await afterMutation();
              }, 'btn btn-sm btn-primary'),
              button('拒绝', async () => {
                const done = await formDialog({
                  title: `拒绝「${p.title}」`,
                  description: '会删除这个频道的全部索引并拉黑，以后不再收录。',
                  fields: [{ name: 'note', label: '原因', required: true, maxlength: 200, placeholder: '例如：网赌引流、内容涉嫌违法' }],
                  submitLabel: '拒绝',
                  tone: 'danger',
                  onSubmit: (v) => api(`/api/admin/peers/${p.id}/review`, { method: 'POST', body: { approve: false, note: v.note } }),
                });
                if (done) { toast(`「${p.title}」已拒绝`); await afterMutation(); }
              }));
          }
          if (p.status !== 'active') return h('span', { class: 'muted', text: '—' });
          return button('下架', async () => {
            const res = await takedownDialog({ target: String(p.id), title: `下架「${p.title}」` });
            if (res) { toast(takedownSummary(res)); await afterMutation(); }
          }, 'btn btn-sm btn-danger');
        },
      },
    ],
  });

  const pager = h('div', { class: 'pager' },
    offset > 0 ? h('a', { class: 'btn btn-sm', href: hashFor(routeSection, { ...routeExtra, q, status, offset: Math.max(0, offset - LIMIT) }), text: '上一页' }) : null,
    h('span', { class: 'muted small', text: peers.length ? `第 ${offset + 1}–${offset + peers.length} 条` : '' }),
    peers.length === LIMIT ? h('a', { class: 'btn btn-sm', href: hashFor(routeSection, { ...routeExtra, q, status, offset: offset + LIMIT }), text: '下一页' }) : null);

  const addRule = button('添加黑名单规则', async () => {
    const done = await formDialog({
      title: '添加黑名单规则',
      description: '命中的频道不会进入采集，也不会出现在搜索结果里。',
      fields: [
        {
          name: 'rule_type', label: '规则类型', type: 'select', value: 'username',
          options: [['peer_id', '频道/群组 ID'], ['username', '用户名'], ['keyword', '关键词'], ['regex', '正则']],
        },
        { name: 'pattern', label: '匹配内容', required: true, maxlength: 200, placeholder: '例如：@spam_channel / -100123 / 网赌' },
        { name: 'reason', label: '原因', required: true, maxlength: 200 },
      ],
      submitLabel: '添加',
      onSubmit: (v) => api('/api/blacklist', { method: 'POST', body: v }),
    });
    if (done) { toast('黑名单规则已添加'); await afterMutation(); }
  });

  const ruleTable = dataTable({
    caption: '黑名单规则',
    rows: rules,
    empty: '黑名单是空的。',
    columns: [
      { label: '规则', render: ([id, type, pattern]) => [h('span', { class: 'mono muted', text: `#${id} ` }), h('span', { class: 'mono wrap-anywhere', text: pattern }), h('span', { class: 'sub', text: LABELS.rule[type] || type })] },
      { label: '原因', render: ([, , , reason]) => h('span', { class: 'wrap-anywhere', text: reason || '—' }) },
      {
        label: '操作',
        render: ([id, type, pattern]) => button('移除', async () => {
          const ok = await formDialog({
            title: `移除黑名单规则 #${id}`,
            description: '移除后对应频道恢复为正常状态，下次采集会重新收录。已删除的索引不会自动恢复。',
            summary: kv([['类型', LABELS.rule[type] || type], ['规则', h('code', { class: 'wrap-anywhere', text: pattern })]]),
            submitLabel: '移除',
            tone: 'danger',
            onSubmit: () => api(`/api/admin/blacklist/${id}`, { method: 'DELETE' }),
          });
          if (ok) { toast(`规则 #${id} 已移除`); await afterMutation(); }
        }),
      },
    ],
  });

  const rereview = button('重审', async () => {
    const ok = await formDialog({
      title: '重新审核全部频道',
      description: '按当前规则（语言、网赌、诈骗、涉未成年）和 AI 审核（如已配置）重新检查所有已收录频道：违规的下架拉黑，非中文的下线，拿不准的转为待审核。人工做过决定的频道不会被改动。',
      fields: [
        { name: 'fresh_ai', label: '让 AI 重新判断之前已通过的频道（审核标准改过后用，会产生 AI 调用费用）', type: 'checkbox' },
      ],
      submitLabel: '开始',
      onSubmit: (v) => api('/api/admin/curation/rereview', { method: 'POST', body: { fresh_ai: v.fresh_ai } }),
    });
    if (ok) toast('已开始重新审核，完成后可在操作日志查看结果');
  });

  if (nav.section === 'rule-center') {
    const topBar = h('div', { class: 'toolbar list-toolbar' },
      ruleTabs('takedown'),
      h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), target),
      h('button', { type: 'button', class: 'btn btn-sm btn-primary', text: '下架', onclick: () => run(null, submitTakedown) }),
      rereview);
    return {
      actions: [],
      body: h('div', { class: 'stack' },
        topBar,
        status === 'pending' && peers.length ? h('div', { class: 'callout' },
          h('span', { text: '这些频道是自动发现的，规则或 AI 拿不准，需要你决定：通过后才会出现在搜索结果里，并继续顺着它的链接扩散。' })) : null,
        h('div', { class: 'section-gap' }, panel('已收录频道', h('div', { class: 'stack' }, searchForm, peerTable, pager))),
        h('div', { class: 'section-gap' }, panel('黑名单', ruleTable, { hint: `${rules.length} 条规则；命中的频道不会出现在搜索结果里`, actions: [addRule] }))),
    };
  }
  return {
    actions: [rereview],
    body: h('div', {},
      status === 'pending' && peers.length ? h('div', { class: 'callout' },
        h('span', { text: '这些频道是自动发现的，规则或 AI 拿不准，需要你决定：通过后才会出现在搜索结果里，并继续顺着它的链接扩散。' })) : null,
      panel('下架内容', takedownForm, { hint: '处理侵权投诉、诈骗频道或其他违规内容' }),
      h('div', { class: 'section-gap' }, panel('已收录频道', h('div', { class: 'stack' }, searchForm, peerTable, pager))),
      h('div', { class: 'section-gap' }, panel('黑名单', ruleTable, { hint: `${rules.length} 条规则；命中的频道不会出现在搜索结果里`, actions: [addRule] }))),
  };
}

// ---------------------------------------------------------------------------- ranking

const WEIGHT_GROUPS = [
  ['相关性门槛', [
    ['min_relative_bm25', '字面匹配最低强度（相对第一名）', 0, 1, 0.01],
    ['min_vector_similarity', '语义召回最低相似度', 0, 1, 0.01],
  ]],
  ['相关性', [
    ['bm25_weight', 'BM25 字面匹配', 0, 1, 0.01],
    ['vector_weight', '语义向量', 0, 1, 0.01],
    ['media_code_exact_boost', '番号精确命中加权', 0, 1.5, 0.01],
  ]],
  ['质量与信誉', [
    ['tgcred_weight', 'TGCred 频道权威度', 0, 1, 0.01],
    ['video_quality_weight', '长片 / 高清质量', 0, 1, 0.01],
    ['engagement_weight', '互动量', 0, 1, 0.01],
    ['quality_weight', '频道质量（互动、传播、活跃、内容）', 0, 1, 0.01],
    ['adult_interest_weight', '个人成人兴趣（按用户自动学习）', 0, 1, 0.01],
    ['freshness_weight', '新鲜度', 0, 1, 0.01],
    ['bayesian_ctr_weight', '点击率（贝叶斯平滑）', 0, 1, 0.01],
    ['user_affinity_weight', '用户偏好', 0, 1, 0.01],
  ]],
  ['惩罚', [
    ['bait_clip_penalty', '引流短片惩罚', 0, 1.2, 0.01],
    ['impersonation_scam_penalty', '高仿刷量频道惩罚', 0, 1.2, 0.01],
  ]],
  ['结构参数', [
    ['freshness_half_life_hours', '新鲜度半衰期（小时）', 1, 720, 1],
    ['simhash_hamming_threshold', '近似去重阈值（SimHash 汉明距离）', 0, 16, 1],
    ['max_per_peer_per_page', '单页同一频道最多条数', 1, 10, 1],
  ]],
];

const BREAKDOWN = [
  ['media_code_exact_boost', '番号'], ['bm25_component', 'BM25'], ['vector_component', '向量'],
  ['tgcred_component', 'TGCred'], ['video_quality_component', '质量'], ['engagement_component', '互动'], ['quality_component', '质量'], ['interest_component', '兴趣'],
  ['freshness_component', '新鲜度'], ['bayesian_ctr_component', 'CTR'], ['user_affinity_component', '偏好'],
];

function renderExplainResult(resp) {
  const meta = h('p', { class: 'muted small' },
    `归一化：${resp.normalized_query || '—'} · 识别番号：${resp.extracted_codes.length ? resp.extracted_codes.join('、') : '无'} · 候选 ${fmtNum(resp.total_candidates)} 条 · 耗时 ${resp.latency_ms} ms`,
    resp.safe_ios_filtered_count ? ` · iOS 合规屏蔽 ${resp.safe_ios_filtered_count} 条` : '');
  const adNodes = (Array.isArray(resp.ranked_ads) ? resp.ranked_ads : []).map((ad) => h('div', { class: 'hit-card' },
    h('div', { class: 'meta' },
      h('span', { class: 'badge warn', text: `关键词排名 #${ad.order_id}` }),
      `第 ${ad.rank} 名 · ${ad.advertiser || ''}`),
    h('h3', {}, extLink(ad.target_url, ad.title))));
  if (resp.top_ad) {
    adNodes.push(h('div', { class: 'hit-card' },
      h('div', { class: 'meta' }, h('span', { class: 'badge warn', text: `置顶广告 #${resp.top_ad.campaign_id}` }), resp.top_ad.advertiser),
      h('h3', {}, extLink(resp.top_ad.target_url, resp.top_ad.title))));
  }
  if (!resp.hits.length) return h('div', { class: 'stack' }, meta, ...adNodes, h('p', { class: 'empty', text: '没有结果。' }));

  return h('div', { class: 'stack' }, meta, ...adNodes, h('ol', { class: 'hits' }, resp.hits.map((hit, i) => {
    const d = hit.document;
    const b = hit.breakdown || {};
    const body = d.body.length > 220 ? `${d.body.slice(0, 220)}…` : d.body;
    return h('li', { class: 'hit-card' },
      h('header', {},
        h('h3', {}, `${i + 1}. `, extLink(d.url, d.title || '(无标题)')),
        h('span', { class: 'score', text: hit.score.toFixed(3) })),
      h('div', { class: 'meta' },
        h('span', { class: 'badge', text: LABELS.docKind[d.doc_kind] || d.doc_kind }),
        h('span', { class: 'wrap-anywhere', text: `${d.peer_title} · TGCred ${hit.peer_tgcred.toFixed(2)} · ${fmtCompact(hit.peer_member_count)} 成员` }),
        hit.impersonation_warning ? h('span', { class: 'badge bad', text: '疑似高仿刷量' }) : null,
        hit.is_short_preview_clip ? h('span', { class: 'badge warn', text: '引流短片' }) : null,
        hit.folded_similar_count ? h('span', { class: 'badge', text: `折叠同源 ${hit.folded_similar_count} 条` }) : null,
        d.is_nsfw ? h('span', { class: 'chip', text: '成人' }) : null),
      body ? h('p', { class: 'body', text: body }) : null,
      hit.breakdown ? h('div', { class: 'breakdown' },
        BREAKDOWN.filter(([k]) => b[k]).map(([k, label]) => h('span', { text: `${label} +${b[k].toFixed(3)}` })),
        b.bait_clip_penalty ? h('span', { class: 'neg', text: `引流惩罚 -${b.bait_clip_penalty.toFixed(3)}` }) : null,
        b.impersonation_penalty ? h('span', { class: 'neg', text: `高仿惩罚 -${b.impersonation_penalty.toFixed(3)}` }) : null) : null);
  })));
}

async function renderRanking(params) {
  let saved = await api('/api/weights');
  const current = { ...saved };
  const keys = WEIGHT_GROUPS.flatMap(([, items]) => items.map(([k]) => k));
  const controls = new Map();
  const dirty = h('span', { class: 'dirty', hidden: true, text: '有未保存的修改' });
  const markDirty = () => { dirty.hidden = keys.every((k) => Number(current[k]) === Number(saved[k])); };
  const setValue = (key, val) => {
    current[key] = val;
    const c = controls.get(key);
    c.range.value = val;
    c.num.value = val;
  };

  const fieldsets = WEIGHT_GROUPS.map(([title, items]) => h('fieldset', {}, h('legend', { text: title }), items.map(([key, label, min, max, step]) => {
    const id = `w-${key}`;
    const parse = (v) => (step >= 1 ? Math.round(Number(v)) : Number(v));
    const range = h('input', { type: 'range', min, max, step, value: current[key], 'aria-labelledby': `${id}-label` });
    const num = h('input', { type: 'number', id, min, max, step, value: current[key] });
    range.addEventListener('input', () => { current[key] = parse(range.value); num.value = current[key]; markDirty(); });
    num.addEventListener('input', () => {
      if (num.value === '' || !num.checkValidity()) return;
      current[key] = parse(num.value);
      range.value = current[key];
      markDirty();
    });
    controls.set(key, { range, num });
    return h('div', { class: 'weight' }, h('label', { for: id, id: `${id}-label`, text: label }), range, num);
  })));

  const out = h('div', { class: 'stack' }, h('p', { class: 'muted', text: '输入一个查询，查看每条结果的得分构成。' }));
  const q = h('input', { type: 'search', name: 'q', required: true, value: params.get('q') || '', class: 'grow', placeholder: '番号、关键词或频道名', 'aria-label': '查询词' });
  const vf = h('select', { name: 'video_filter', 'aria-label': '视频筛选' },
    [['all', '全部'], ['long', '长片 >15 分钟'], ['hd', '1080P / 4K'], ['sub', '中文字幕'], ['pack', '合集']].map(([v, l]) => h('option', { value: v, text: l })));
  const profile = h('select', { name: 'bot_profile', 'aria-label': '机器人模式' },
    [['full_access', '无限制机器人'], ['safe_ios', 'iOS 合规机器人']].map(([v, l]) => h('option', { value: v, text: l })));
  const runExplain = async () => {
    if (!q.value.trim()) return;
    out.replaceChildren(h('p', { class: 'loading', text: '检索中…' }));
    try {
      const resp = await api('/api/search/explain', { method: 'POST', body: { query: q.value.trim(), video_filter: vf.value, bot_profile: profile.value } });
      out.replaceChildren(renderExplainResult(resp));
    } catch (err) {
      out.replaceChildren(h('p', { class: 'neg', text: errorMessage(err) }));
    }
  };
  const explainForm = h('form', { class: 'toolbar', onsubmit: (e) => { e.preventDefault(); runExplain(); } },
    q, vf, profile, h('button', { type: 'submit', class: 'btn btn-primary', text: '检索' }));

  const weightsForm = h('form', {
    class: 'weights',
    onsubmit: (e) => e.preventDefault(),
  }, fieldsets,
  h('div', { class: 'row' },
    button('保存并生效', async () => {
      const r = await api('/api/weights', { method: 'PUT', body: current });
      saved = { ...r.weights };
      markDirty();
      toast('排序权重已保存，立即生效');
      if (q.value.trim()) await runExplain();
    }, 'btn btn-primary'),
    button('撤销修改', async () => { for (const k of keys) setValue(k, saved[k]); markDirty(); }),
    dirty));

  if (q.value.trim()) runExplain();
  return {
    actions: [button('重算 TGCred 与质量分', async () => {
      const r = await api('/api/tgcred/recompute', { method: 'POST' });
      toast(`已重算 ${fmtNum(r.recomputed_peers)} 个频道的 TGCred 与质量分`);
      if (q.value.trim()) await runExplain();
    }), button('重建语义向量', async () => {
      const ok = await formDialog({
        title: '重建语义向量',
        description: '把所有频道卡片和需要向量的帖子重新向量化，写入当前的向量库。更换向量模型后需要做一次；期间搜索照常可用，只是语义匹配会逐步恢复。完成后可在操作日志查看结果。',
        submitLabel: '开始',
        onSubmit: () => api('/api/admin/vectors/rebuild', { method: 'POST' }),
      });
      if (ok) toast('已开始重建语义向量');
    })],
    body: h('div', { class: 'cols' },
      panel('排序权重', weightsForm, { hint: '保存后立即生效，并写入数据库' }),
      panel('结果透视', h('div', { class: 'stack' }, explainForm, out))),
  };
}

// ---------------------------------------------------------------------------- keywords

async function renderHitRules() {
  const data = await api('/api/admin/keywords');
  const categories = Array.isArray(data.categories) ? data.categories : [];

  const save = async (cat, terms) => {
    await api(`/api/admin/keywords/${cat.id}`, { method: 'PUT', body: { terms } });
    await afterMutation();
  };

  const termsCell = (cat) => {
    const locked = new Set(cat.locked || []);
    if (!cat.terms.length) return h('span', { class: 'muted', text: '暂无关键词' });
    return h('ul', { class: 'term-list', 'aria-label': `${cat.label}词条` }, cat.terms.map((term) => {
      const isLocked = locked.has(term);
      return h('li', { class: `term${isLocked ? ' locked' : ''}` },
        h('span', { text: term }),
        isLocked
          ? h('span', { class: 'lock', title: '锁定词：只能在代码里修改', 'aria-label': '锁定', text: '锁定' })
          : [
            h('button', {
              type: 'button', class: 'term-btn', 'aria-label': `修改 ${term}`, text: '改',
              onclick: async () => {
                const done = await formDialog({
                  title: `修改「${term}」`, description: cat.label,
                  fields: [{ name: 'term', label: '新的词', required: true, maxlength: 40, value: term }],
                  submitLabel: '保存',
                  onSubmit: (v) => save(cat, cat.terms.map((t) => (t === term ? v.term : t))),
                });
                if (done) toast(`已修改「${term}」`);
              },
            }),
            h('button', {
              type: 'button', class: 'term-btn', 'aria-label': `删除 ${term}`, text: '×',
              onclick: async () => {
                const done = await formDialog({
                  title: `删除「${term}」？`,
                  description: ['hard_block', 'minor_strong'].includes(cat.id)
                    ? `从「${cat.label}」里移除，立即生效：之后含有「${term}」的涉未成年内容将不再被这条规则拦截。`
                    : `从「${cat.label}」里移除。立即生效。`,
                  submitLabel: '删除', tone: 'danger',
                  onSubmit: () => save(cat, cat.terms.filter((t) => t !== term)),
                });
                if (done) toast(`已删除「${term}」`);
              },
            }),
          ]);
    }));
  };

  const addTerms = async (cat) => {
    const done = await formDialog({
      title: `添加关键词到「${cat.label}」`,
      description: cat.description || '',
      fields: [{ name: 'terms', label: '关键词（多个用逗号或空格分开）', required: true, maxlength: 400 }],
      submitLabel: '添加',
      onSubmit: async (v) => {
        const added = String(v.terms || '').split(/[,，\s]+/).map((t) => t.trim()).filter(Boolean);
        if (!added.length) throw new Error('请输入至少一个关键词');
        await save(cat, [...cat.terms, ...added]);
      },
    });
    if (done) toast(`已添加到「${cat.label}」`);
  };

  const resetCat = async (cat) => {
    const done = await formDialog({
      title: `「${cat.label}」恢复默认？`,
      description: '会用内置的默认词表替换当前列表，你添加的词会被移除。',
      submitLabel: '恢复默认', tone: 'danger',
      onSubmit: () => api(`/api/admin/keywords/${cat.id}/reset`, { method: 'POST' }),
    });
    if (done) { toast(`「${cat.label}」已恢复默认`); await afterMutation(); }
  };

  const table = dataTable({
    caption: '命中规则',
    rows: categories,
    selectable: false,
    empty: '暂无命中规则。',
    columns: [
      {
        label: '规则',
        render: (cat) => h('div', { class: 'row' },
          h('b', { text: cat.label }),
          h('span', { class: 'chip', text: String(cat.terms.length) }),
          infoDot(cat.description || cat.label)),
      },
      { label: '关键词', render: termsCell },
      {
        label: '操作', class: 'tight',
        render: (cat) => h('div', { class: 'row actions-nowrap' },
          button('添加', () => addTerms(cat), 'btn btn-sm btn-primary'),
          button('恢复默认', () => resetCat(cat), 'btn btn-sm btn-quiet')),
      },
    ],
  });
  table.classList.add('rule-hit-table-wrap');

  const testInput = h('input', {
    type: 'search', placeholder: '输入文本，测试会命中哪些规则', 'aria-label': '测试文本',
  });
  const testOut = h('div');
  const verdictText = { accept: '通过', reject: '拒绝', review: '转人工审核' };
  const testBar = h('form', {
    class: 'toolbar list-toolbar',
    onsubmit: async (e) => {
      e.preventDefault();
      const text = testInput.value.trim();
      if (!text) return;
      await run(e.submitter, async () => {
        const r = await api('/api/admin/keywords/test', { method: 'POST', body: { text } });
        const v = r.channel_verdict;
        testOut.replaceChildren(panel('测试结果', kv([
          ['作为内容 / 频道', r.content.blocked ? h('span', { class: 'badge bad', text: `拦截：${r.content.reason}` }) : h('span', { class: 'badge good', text: '不拦截' })],
          ['作为搜索词', r.query.blocked ? h('span', { class: 'badge bad', text: `拒绝：${r.query.reason}` }) : h('span', { class: 'badge good', text: '允许' })],
          ['年龄存疑', r.age_review ? `命中「${r.age_review[0]}」+「${r.age_review[1]}」→ 转人工` : '否'],
          ['网赌得分', `${r.gambling_score}（≥ 3 判定网赌）`],
          ['诈骗命中', `${r.fraud_hits}（≥ 2 判定诈骗）`],
          ['频道审核结论', `${verdictText[v.decision] || v.decision}${v.reason ? '：' + (LABELS.reason[v.reason] || v.reason) : ''}${v.note ? '（' + v.note + '）' : ''}`],
        ])));
      });
    },
  },
    ruleTabs('hit'),
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), testInput),
    h('button', { type: 'submit', class: 'btn btn-sm btn-primary', text: '测试' }),
    button('重审', async () => {
      await api('/api/admin/curation/rereview', { method: 'POST' });
      toast('已开始重新审核，完成后可在操作日志查看结果');
    }, 'btn btn-sm'));

  return { actions: [], body: h('div', { class: 'stack' }, testBar, testOut, table) };
}

async function renderTakedownRules(params) {
  const content = await renderContent(params, { section: 'rule-center', extra: { tab: 'takedown' } });
  const body = content.body;
  const topBar = body.firstChild;
  const rest = [...body.children].slice(1);
  return {
    actions: content.actions || [],
    body: h('div', { class: 'stack' },
      topBar,
      panel('自动下架口径', kv([
        ['语言', '非中文频道下线；人工复核结论优先'],
        ['网赌', '赌博得分 ≥ 3 判定'],
        ['诈骗', '诈骗命中 ≥ 2 判定'],
        ['涉未成年', '强拦截命中直接下架或转人工'],
        ['AI 审核', '已配置时参与分流；拿不准转人工'],
        ['黑名单', '按 ID / 用户名 / 关键词 / 正则阻断收录与展示'],
      ]), { hint: '阈值属于安全策略；词表在「命中规则」Tab 维护，下架操作与黑名单管理在下方。' }),
      ...rest),
  };
}

// ---------------------------------------------------------------------------- audit

async function renderAudit() {
  const entries = await api('/api/admin/audit?limit=200');
  return {
    actions: [refreshButton()],
    body: dataTable({
      caption: '操作日志',
      rows: entries,
      empty: '还没有操作记录。',
      columns: [
        { label: '时间', render: (e) => time(e.created_at) },
        { label: '操作', render: (e) => LABELS.action[e.action] || e.action },
        { label: '对象', render: (e) => h('span', { class: 'mono wrap-anywhere', text: e.target || '—' }) },
        {
          label: '详情',
          render: (e) => {
            const text = JSON.stringify(e.detail);
            if (!text || text === '{}') return h('span', { class: 'muted', text: '—' });
            return text.length <= 100
              ? h('code', { class: 'wrap-anywhere', text })
              : h('details', {}, h('summary', { class: 'small', text: `${text.slice(0, 80)}…` }),
                h('code', { class: 'wrap-anywhere', text: JSON.stringify(e.detail, null, 1) }));
          },
        },
      ],
    }),
  };
}

// ---------------------------------------------------------------------------- earning rules

async function renderEarningRules() {
  const data = await api('/api/admin/earning-rules');
  const r = data.rules || {};
  const inv = r.invite || {};
  const promo = r.promo || {};
  const follow = r.follow_channel || {};
  const uv = r.group_uv || {};
  const usd = (cents) => (Number(cents || 0) / 100).toFixed(2);
  const num = (name) => {
    const el = form.elements.namedItem(name);
    return toCents(el ? el.value : '0');
  };
  const checked = (name) => Boolean(form.elements.namedItem(name)?.checked);

  const form = h('form', {
    class: 'stack',
    onsubmit: async (e) => {
      e.preventDefault();
      const body = {
        invite: {
          enabled: checked('invite_enabled'),
          l1_cents: num('invite_l1'),
          l2_cents: num('invite_l2'),
          valid_within_days: Math.max(1, Math.round(Number(form.elements.namedItem('invite_days')?.value || 1))),
          search_enabled: checked('invite_search_enabled'),
          search_l1_per_valid_cents: num('invite_search_l1'),
          search_l2_per_valid_cents: num('invite_search_l2'),
          search_friend_daily_cap_cents: num('invite_search_friend_cap'),
          search_daily_cap_cents: num('invite_search_daily_cap'),
          search_lifetime_cap_cents: num('invite_search_lifetime_cap'),
          search_global_daily_cap_cents: num('invite_search_global_cap'),
          global_daily_cap_cents: num('invite_global_cap'),
        },
        promo: {
          enabled: checked('promo_enabled'),
          badge_enabled: checked('promo_badge_enabled'),
          bio_enabled: checked('promo_bio_enabled'),
          first_cents: num('promo_first'),
          daily_min_cents: num('promo_min'),
          daily_max_cents: num('promo_max'),
        },
        follow_channel: {
          enabled: checked('follow_enabled'),
          first_cents: num('follow_first'),
          daily_min_cents: num('follow_min'),
          daily_max_cents: num('follow_max'),
        },
        group_uv: {
          enabled: checked('uv_enabled'),
          cents_per_uv: num('uv_cents'),
          group_daily_cap_cents: num('uv_group_cap'),
          global_daily_cap_cents: num('uv_global_cap'),
        },
      };
      const nums = [
        ...Object.values(body.invite).filter((v) => typeof v === 'number'),
        ...Object.values(body.promo).filter((v) => typeof v === 'number'),
        ...Object.values(body.follow_channel).filter((v) => typeof v === 'number'),
        ...Object.values(body.group_uv).filter((v) => typeof v === 'number'),
      ];
      if (nums.some((v) => !Number.isFinite(v) || v < 0)) {
        toast('金额与上限不能为负数');
        return;
      }
      if (body.promo.daily_min_cents > body.promo.daily_max_cents || body.follow_channel.daily_min_cents > body.follow_channel.daily_max_cents) {
        toast('每日随机下限不能大于上限');
        return;
      }
      try {
        await api('/api/admin/earning-rules', { method: 'POST', body });
        toast('收益规则已保存，立即生效');
        await afterMutation();
      } catch (err) {
        toast(`保存失败：${errorMessage(err)}`);
      }
    },
  });

  form.append(
    h('div', { class: 'callout' },
      h('b', { text: '统一收益引擎。' }),
      h('span', { text: ' 所有用户收益都写入同一钱包账本；金额最小单位为 $0.01（1 分），日界为北京时间（UTC+8）。搜索类收益按自然日聚合、次日结算；违规回收使用追加的反冲流水。' })),
    formCard('邀请与好友搜索返佣', '有效用户 = 点击邀请链接绑定后 N 天内完成一次有效搜索（首页、非空关键词、有自然结果）。好友搜索返佣按日结算到受益人收益余额。', [
      fieldEl({ type: 'checkbox', name: 'invite_enabled', label: '启用邀请奖励与好友搜索返佣', value: inv.enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_l1', label: '一级邀请奖励（美元）', value: usd(inv.l1_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_l2', label: '二级邀请奖励（美元）', value: usd(inv.l2_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_days', label: '有效用户窗口（天）', value: Number(inv.valid_within_days || 7), min: 1, max: 90, step: '1' }, 'earn'),
      fieldEl({ type: 'checkbox', name: 'invite_search_enabled', label: '启用好友搜索返佣', value: inv.search_enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_l1', label: '一级：每次有效搜索返佣（美元）', value: usd(inv.search_l1_per_valid_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_l2', label: '二级：每次有效搜索返佣（美元）', value: usd(inv.search_l2_per_valid_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_friend_cap', label: '单个好友每日返佣上限（美元，0=不限）', value: usd(inv.search_friend_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_daily_cap', label: '单受益人每日上限（美元，0=不限）', value: usd(inv.search_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_lifetime_cap', label: '单受益人累计上限（美元，0=不限）', value: usd(inv.search_lifetime_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_global_cap', label: '全站每日搜索返佣上限（美元，0=不限）', value: usd(inv.search_global_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_global_cap', label: '全站每日邀请奖励上限（美元，0=不限）', value: usd(inv.global_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
    ]),
    formCard('推广任务奖励', '昵称奖与简介奖每日各限一次；首次按首次奖励，之后在每日随机范围内发放。', [
      fieldEl({ type: 'checkbox', name: 'promo_enabled', label: '启用推广任务奖励', value: promo.enabled }, 'earn'),
      fieldEl({ type: 'checkbox', name: 'promo_badge_enabled', label: '昵称奖励', value: promo.badge_enabled }, 'earn'),
      fieldEl({ type: 'checkbox', name: 'promo_bio_enabled', label: '个人简介奖励', value: promo.bio_enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'promo_first', label: '首次奖励（美元）', value: usd(promo.first_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'promo_min', label: '后续每日随机下限（美元）', value: usd(promo.daily_min_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'promo_max', label: '后续每日随机上限（美元）', value: usd(promo.daily_max_cents), min: 0, step: '0.01' }, 'earn'),
    ]),
    formCard('关注官方频道奖励', '用户关注系统设置中的官方频道后，每日可领一次；首次与后续随机奖励分别配置。', [
      fieldEl({ type: 'checkbox', name: 'follow_enabled', label: '启用关注官方频道奖励', value: follow.enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'follow_first', label: '首次奖励（美元）', value: usd(follow.first_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'follow_min', label: '每日随机下限（美元）', value: usd(follow.daily_min_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'follow_max', label: '每日随机上限（美元）', value: usd(follow.daily_max_cents), min: 0, step: '0.01' }, 'earn'),
    ]),
    formCard('群搜索分成（UV）', '按群 + 北京时间自然日去重搜索用户计费，排除群主本人；次日结算到群主收益余额。', [
      fieldEl({ type: 'checkbox', name: 'uv_enabled', label: '启用群搜索分成', value: uv.enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'uv_cents', label: '每个独立搜索用户分成（美元）', value: usd(uv.cents_per_uv), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'uv_group_cap', label: '单群每日上限（美元，0=不限）', value: usd(uv.group_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'uv_global_cap', label: '全站每日上限（美元，0=不限）', value: usd(uv.global_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
    ]),
    formActions(h('button', { type: 'submit', class: 'btn btn-primary', text: '保存收益规则' })));

  const settleCard = formCard('结算状态', '后台每 5 分钟自动补结已完成自然日，并补发已达标的邀请奖励；可手动立即触发（幂等，不会重复入账）。', [
    kv([
      ['结算游标（下一个待结日）', data.cursor || '尚未初始化（首次结算从当天开始）'],
      ['手动结算', button('立即结算', async () => {
        try {
          const res = await api('/api/admin/earnings/settle', { method: 'POST', body: {} });
          const sm = res.summary || {};
          toast(`结算完成：入账 ${sm.credited_cents || 0} 分（${sm.credited_cents ? (sm.credited_cents / 100).toFixed(2) : '0.00'} USDT），重复 ${sm.duplicates || 0}，达上限 ${sm.capped || 0}`);
          await afterMutation();
        } catch (err) {
          toast(`结算失败：${errorMessage(err)}`);
        }
      }, 'btn')],
    ]),
  ]);

  return { actions: [], body: h('div', { class: 'stack' }, form, settleCard) };
}

// ---------------------------------------------------------------------------- payment channels

async function renderPaymentChannels() {
  const data = await api('/api/admin/payment-channels');
  const c = data.channel || {};
  const usd = (cents) => (Number(cents || 0) / 100).toFixed(2);
  const form = h('form', {
    class: 'stack',
    onsubmit: async (e) => {
      e.preventDefault();
      const read = (name) => form.elements.namedItem(name);
      const body = {
        enabled: Boolean(read('enabled')?.checked),
        min_cents: toCents(read('min_usd')?.value || '0'),
        max_cents: toCents(read('max_usd')?.value || '0'),
        credit_mode: read('credit_mode')?.value || 'actual',
      };
      if (!Number.isFinite(body.min_cents) || body.min_cents < 1) {
        toast('单笔充值下限必须大于 0');
        return;
      }
      if (body.max_cents < body.min_cents) {
        toast('单笔充值上限不能小于下限');
        return;
      }
      try {
        await api('/api/admin/payment-channels', { method: 'POST', body });
        toast('收款通道已保存');
        await afterMutation();
      } catch (err) {
        toast(`保存失败：${errorMessage(err)}`);
      }
    },
  });

  const runtimeNotice = c.runtime_configured
    ? h('div', { class: 'callout' },
      h('b', { text: '收款网关已加载。' }),
      h('span', { text: ' 密钥与网关地址由环境变量管理；本页控制启停、单笔额度与记账模式。' }))
    : h('div', { class: 'callout' },
      h('b', { text: '⚠️ 收款网关尚未配置。' }),
      h('span', { text: ' 需在服务端设置 PAYMENTS_ENABLED=true 与 EPUSDT_PID / EPUSDT_SECRET_KEY / EPUSDT_BASE_URL 后重启，否则无法启用收款通道。' }));

  form.append(
    runtimeNotice,
    formCard('通道开关与额度', '保存后立即生效，无需重启。', [
      fieldEl({ type: 'checkbox', name: 'enabled', label: '启用收款通道（关闭后用户无法创建充值订单）', value: c.enabled }, 'paychan'),
      fieldEl({ type: 'number', name: 'min_usd', label: '单笔充值下限（美元）', value: usd(c.min_cents), min: 0.01, step: '0.01' }, 'paychan'),
      fieldEl({ type: 'number', name: 'max_usd', label: '单笔充值上限（美元）', value: usd(c.max_cents), min: 0.01, step: '0.01' }, 'paychan'),
      fieldEl({
        type: 'select', name: 'credit_mode', label: '到账记账模式', value: c.credit_mode,
        options: [['actual', '按链上实际到账（推荐）'], ['fiat', '按订单法币金额']],
        help: '实际到账按收到的结算币数量折算；法币金额按用户下单时的美元金额入账。',
      }, 'paychan'),
    ]),
    formCard('网关信息（只读）', '以上字段来自服务端环境变量，修改后需重启；密钥不会回显。', [
      kv([
        ['服务商', `${c.display_name || c.provider || '—'}${c.provider ? `（${c.provider}）` : ''}`],
        ['运行时配置', c.runtime_configured ? '已加载' : '未加载'],
        ['结算币种 / 网络', `${(c.token || '—').toUpperCase()} · ${(c.network || '—').toUpperCase()}`],
        ['法币汇率', c.fiat_per_usd ? `1 USD ≈ ${c.fiat_per_usd} ${(c.currency || '').toUpperCase()}` : '—'],
        ['PID', c.pid_configured ? '已配置' : '未配置'],
        ['密钥', c.secret_configured ? '已配置' : '未配置'],
        ['网关地址', h('code', { class: 'wrap-anywhere', text: c.base_url || '—' })],
        ['回调地址', h('code', { class: 'wrap-anywhere', text: c.notify_url || '—' })],
        ['支付完成跳转', h('code', { class: 'wrap-anywhere', text: c.redirect_url || '—' })],
        ['旧版 Webhook', c.legacy_webhook_enabled ? '已启用' : '未启用'],
      ]),
    ]),
    formActions(h('button', { type: 'submit', class: 'btn btn-primary', text: '保存收款通道' })));

  return { actions: [], body: form };
}

// ---------------------------------------------------------------------------- payments

async function renderPayments(params) {
  let provider = null;
  try {
    provider = await api('/api/payments/providers');
  } catch (err) {
    if (err.status !== 503) throw err;
  }
  const data = await api('/api/payments/orders?limit=500');
  const allOrders = data.orders || [];
  const status = params.get('status') || 'all';
  const page = Math.max(1, Number(params.get('page')) || 1);
  const pageSize = 20;
  const filtered = status === 'all' ? allOrders : allOrders.filter((o) => o.status === status);
  const pages = Math.max(1, Math.ceil(filtered.length / pageSize));
  const current = Math.min(page, pages);
  const orders = filtered.slice((current - 1) * pageSize, current * pageSize);
  const paid = allOrders.filter((o) => o.status === 'paid');
  const paidCents = paid.reduce((sum, o) => sum + Number(o.paid_cents || 0), 0);
  const pending = allOrders.filter((o) => o.status === 'pending').length;

  const create = provider ? button('建充值订单', async () => {
    const r = await formDialog({
      title: '创建充值订单',
      description: '为用户创建一笔推广金充值订单，返回 EPUSDT 收银台链接。',
      fields: [
        { name: 'uid', label: 'Telegram UID', type: 'number', required: true },
        { name: 'amount', label: '金额（USDT）', type: 'number', required: true, min: String(provider.min_cents / 100), step: '0.01' },
      ],
      submitLabel: '创建',
      onSubmit: (v) => api('/api/payments/epusdt/create', {
        method: 'POST',
        body: { tg_user_id: Number(v.uid), amount_cents: toCents(v.amount) },
      }),
    });
    if (r) {
      toast(`订单 ${r.order_id} 已创建${r.payment_url ? '，收银台：' + r.payment_url : ''}`);
      await renderRoute();
    }
  }, 'btn') : null;

  const exportCsv = button('导出 CSV', () => {
    const header = ['order_id', 'tg_user_id', 'amount_cents', 'paid_cents', 'status', 'trade_id', 'block_transaction_id', 'created_at', 'paid_at'];
    const lines = [header.join(',')];
    for (const o of filtered) {
      lines.push(header.map((key) => `"${String(o[key] ?? '').replace(/"/g, '""')}"`).join(','));
    }
    const blob = new Blob(['\uFEFF' + lines.join('\n')], { type: 'text/csv;charset=utf-8' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = `payment-orders-${new Date().toISOString().slice(0, 10)}.csv`;
    a.click();
    URL.revokeObjectURL(a.href);
  }, 'btn');

  const tabs = filterTabs('payments', status, [
    ['all', '全部'],
    ['pending', '待支付'],
    ['paid', '已支付'],
    ['expired', '已过期'],
    ['failed', '失败'],
  ], '支付状态');

  const pager = h('div', { class: 'row section-gap' },
    current > 1 ? h('a', { class: 'btn btn-sm', href: hashFor('payments', { status, page: current - 1 }), text: '上一页' }) : null,
    h('span', { class: 'muted', text: `第 ${current}/${pages} 页 · 共 ${fmtNum(filtered.length)} 条` }),
    current < pages ? h('a', { class: 'btn btn-sm', href: hashFor('payments', { status, page: current + 1 }), text: '下一页' }) : null);

  const providerPanel = panel('支付通道', provider
    ? kv([
      ['通道', `${provider.name}（${provider.provider}）`],
      ['币种 / 网络', `${provider.token.toUpperCase()} / ${provider.network}`],
      ['结算法币', provider.currency.toUpperCase()],
      ['单笔范围', `${money(provider.min_cents)} – ${money(provider.max_cents)}`],
    ])
    : h('p', { class: 'empty', text: '当前实例未启用在线支付（PAYMENTS_ENABLED=false 或 EPUSDT_* 未配置）。' }));

  return {
    actions: [create, exportCsv, refreshButton()].filter(Boolean),
    body: h('div', {},
      h('div', { class: 'tiles section-gap' },
        tile('订单数', fmtNum(allOrders.length)),
        tile('待支付', fmtNum(pending)),
        tile('已支付', fmtNum(paid.length)),
        tile('累计入账', money(paidCents))),
      h('div', { class: 'section-gap' }, providerPanel),
      panel('充值订单', h('div', {},
        tabs,
        dataTable({
          caption: '充值订单',
          rows: orders,
          empty: status === 'all' ? '还没有充值订单。' : '这个状态下没有订单。',
          columns: [
            { label: '订单', render: (o) => [h('span', { class: 'mono', text: o.order_id }), h('span', { class: 'sub' }, time(o.created_at))] },
            { label: '用户', render: (o) => uidLink(o.tg_user_id) },
            { label: '金额', num: true, render: (o) => [h('b', { text: money(o.amount_cents) }), o.paid_cents ? h('span', { class: 'sub' }, '实收 ', money(o.paid_cents)) : null] },
            { label: '状态', render: (o) => badge(LABELS.payment, o.status) },
            { label: '链 / 交易', render: (o) => [h('span', { class: 'sub', text: `${o.token.toUpperCase()} / ${o.network}` }), o.block_transaction_id ? h('span', { class: 'mono wrap-anywhere sub', text: o.block_transaction_id }) : null] },
            { label: 'Trade ID', render: (o) => h('span', { class: 'mono wrap-anywhere small', text: o.trade_id || '—' }) },
            { label: '支付时间', render: (o) => o.paid_at ? time(o.paid_at) : h('span', { class: 'muted', text: '—' }) },
          ],
        }),
        pager)),
    ),
  };
}

// ============================================================================
// Shell, router, counts
// ============================================================================

const SECTIONS = [
  { id: 'overview', group: '控制中心', label: '控制中心', title: '控制中心', desc: '待处理事项、搜索分析、资金与索引状态一览。', render: renderOverview },
  { id: 'hot-keywords', group: '热搜管理', label: '热搜榜单', title: '热搜榜单', desc: '创建与编排热搜词：调整顺序、命中分类与启用状态。', render: renderHotKeywords },
  { id: 'hot-categories', group: '热搜管理', label: '内容分类', title: '内容分类', desc: '管理发现页的分类：顺序、图标、名称与启用状态。', render: renderHotCategories },
  { id: 'ranking-newcomer', group: '榜单管理', label: '新秀榜单', title: '新秀榜单', desc: '与频道群组同源；评级为 F 的频道与群组。', render: (p) => renderCollection(p, { board: 'newcomer' }) },
  { id: 'ranking-channel', group: '榜单管理', label: '频道榜单', title: '频道榜单', desc: '与频道群组同源；频道。', render: (p) => renderCollection(p, { board: 'channel' }) },
  { id: 'ranking-group', group: '榜单管理', label: '群组榜单', title: '群组榜单', desc: '与频道群组同源；群组。', render: (p) => renderCollection(p, { board: 'group' }) },
  { id: 'ranking-video', group: '榜单管理', label: '内容榜单', title: '内容榜单', desc: '与内容索引同源。', render: (p) => renderCollectionDocs(p, { board: 'video' }) },
  { id: 'collection', group: '运维管理', label: '频道群组', title: '频道群组', desc: '全部频道与群组；状态=已索引/已隐藏，开关控制是否可搜。', render: renderCollection },
  { id: 'collection-items', group: '运维管理', label: '内容索引', title: '内容索引', desc: '视频、图片、音乐、消息与文件；状态=已索引/已隐藏，开关控制是否可搜。', render: renderCollectionItems },
  { id: 'submission-queue', group: '运维管理', label: '收录审核', title: '收录审核', desc: '频道/群组收录审核：AI 初筛通过为 G，人工确认通过为 F。', render: renderSubmissionQueue },
  { id: 'rule-center', group: '运维管理', label: '规则中心', title: '规则中心', desc: '统一管理收录规则、下架规则与命中规则。', render: renderRuleCenter },
  { id: 'discovery-metrics', group: '运维管理', label: '发现页指标', title: '发现页指标', desc: '发现页曝光、点击与「不感兴趣」反馈闭环；按主体查看被过滤的推荐。', render: renderDiscoveryMetrics },
  { id: 'algorithm-weights', group: '运维管理', hidden: true, label: '收录规则', title: '收录规则', desc: '配置四榜评分权重、准入门槛与收录评级规则。', render: renderAdmissionRules },
  { id: 'user-list', group: '运维管理', label: '用户列表', title: '用户列表', desc: '渠道、来源、频道群组、状态、余额与近期搜索；点击当前余额列可排序。', render: renderUserList },
  { id: 'reports', group: '运维管理', label: '处置风险', countKey: 'open_reports', title: '处置风险', desc: '统一处置用户举报与风险预警事件；支持下架、警告与忽略。', render: renderReports },
  { id: 'content', group: '运维管理', hidden: true, label: '自动下架', countKey: 'pending_peer_reviews', title: '自动下架', desc: '检索已收录频道、审核自动发现的频道、下架违规内容与管理黑名单。', render: renderContent },
  { id: 'ad-slots', group: '营销管理', label: '广告位', title: '广告位', desc: '统一 6 类广告产品目录：价格、时长、容量、目标与频道/群组分成。', render: renderAdSlots },
  { id: 'ads-list', group: '营销管理', label: '广告订单', countKey: 'pending_ad_reviews', title: '广告订单', desc: '统一广告订单状态机：审核、投放、确认、异常、退款与到期。', render: renderAdOrders },
  { id: 'finance-overview', group: '财务管理', label: '财务概览', title: '财务概览', desc: '收入、支出、余额与待结算金额一览。', render: renderFinanceOverview },
  { id: 'earning-rules', group: '财务管理', label: '收益规则', title: '收益规则', desc: '统一配置群搜索分成、邀请与好友搜索返佣、推广任务奖励的开关、金额与上限；修改后立即生效。', render: renderEarningRules },
  { id: 'withdrawals', group: '财务管理', label: '提现管理', countKey: 'pending_withdrawals', title: '提现管理', desc: '群主收益提现。申请时已冻结对应金额；线下打款后标记已打款，驳回会自动退回。', render: renderWithdrawals },
  { id: 'payments', group: '财务管理', label: '订单详情', title: '订单详情', desc: 'EPUSDT 充值订单、回调状态与到账金额。', render: renderPayments },
  { id: 'wallets', group: '财务管理', hidden: true, label: '钱包与流水', title: '钱包与流水', desc: '查询用户余额和流水，手动上分或扣减。每次调整都会写入流水和操作日志。', render: renderWallets },
  { id: 'transactions', group: '财务管理', label: '收支明细', title: '收支明细', desc: '全站钱包流水：充值、广告消耗、群分成、提现冻结/退回与余额兑换。', render: renderTransactions },
  { id: 'payment-channels', group: '财务管理', label: '收款通道', title: '收款通道', desc: '配置收款通道启停、单笔充值范围与记账模式；密钥由环境变量管理。', render: renderPaymentChannels },
  { id: 'task-queue', group: '任务管理', label: '任务队列', title: '任务队列', desc: '用户通过 Bot / MiniApp 发起的搜索任务、耗时、聚合状态与交互事件。', render: renderTaskQueue },
  { id: 'system-settings', group: '系统管理', label: '系统设置', title: '系统设置', desc: '服务状态、索引指标与后台任务心跳；敏感配置由环境变量管理。', render: renderSystemSettings },
  { id: 'permissions', group: '系统管理', label: '权限配置', title: '权限配置', desc: '后台运营、Miniapp 群主、Bot 群管理员与普通用户的权限边界。', render: renderPermissions },
  { id: 'bots', group: 'BOT管理', label: '菜单编排', title: '菜单编排', desc: '仿手机预览的多级菜单树设计器：与线上 Bot 共用同一份 PageView 与实时预览。', render: renderBots },
  { id: 'sub-bots', group: 'BOT管理', label: '系统BOT', title: '系统BOT', desc: '系统级多 BOT（env 主 BOT + 后台添加的系统 BOT）；按受益人管理，名称须包含品牌关键词。', render: renderSubBots },
  { id: 'cloned-bots', group: 'BOT管理', label: '克隆BOT', title: '克隆BOT', desc: '用户克隆 BOT：来源（owner 用户）/ 渠道 / 类型 / 近 7 天活跃用户 / 功能状态 / 每日增长抽屉。', render: renderClonedBots },
  { id: 'keywords', group: '运维管理', hidden: true, label: '命中规则', title: '命中规则', desc: '搜索过滤、内容入库和频道审核共用的命中规则。修改后立即生效，所有改动记入操作日志。', render: renderHitRules },
  { id: 'ranking', group: '系统管理', label: '排序调试', title: '排序调试', desc: '调整排序权重，并用真实查询查看每条结果的得分构成。', render: renderRanking },
  { id: 'audit', group: '系统管理', label: '操作日志', title: '操作日志', desc: '资金、内容治理、收录审核和系统操作的记录。', render: renderAudit },
];

const NAV_ICONS = {
  search: [['circle', { cx: 11, cy: 11, r: 7 }], ['path', { d: 'm21 21-4.3-4.3' }]],
  control: [
    ['path', { d: 'M3.34 19a10 10 0 1 1 17.32 0' }],
    ['path', { d: 'M12 14l4-4' }],
    ['circle', { cx: 12, cy: 14, r: 1 }],
  ],
  hot: [['path', { d: 'M8.5 14.5A2.5 2.5 0 0 0 11 12c0-1.38-.5-2-1-3-1.072-2.143-.224-4.054 2-6 .5 2.5 2 4.9 4 6.5 2 1.6 3 3.5 3 5.5a7 7 0 1 1-14 0c0-1.153.433-2.294 1-3a2.5 2.5 0 0 0 2.5 2.5z' }]],
  rankings: [
    ['path', { d: 'M8 21h8' }],
    ['path', { d: 'M12 17v4' }],
    ['path', { d: 'M7 4h10v5a5 5 0 0 1-10 0z' }],
    ['path', { d: 'M7 5H4.5a1.5 1.5 0 0 0 0 3H7' }],
    ['path', { d: 'M17 5h2.5a1.5 1.5 0 0 1 0 3H17' }],
  ],
  collection: [
    ['path', { d: 'M22 12h-6l-2 3h-4l-2-3H2' }],
    ['path', { d: 'M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z' }],
  ],
  users: [['path', { d: 'M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2' }], ['circle', { cx: 12, cy: 7, r: 4 }]],
  content: [['path', { d: 'M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z' }], ['path', { d: 'm9 12 2 2 4-4' }]],
  marketing: [['path', { d: 'm3 11 18-5v12L3 14v-3z' }], ['path', { d: 'M11.6 16.8a3 3 0 1 1-5.8-1.6' }]],
  finance: [['rect', { x: 2, y: 5, width: 20, height: 14, rx: 2 }], ['path', { d: 'M2 10h20' }]],
  crawler: [
    ['ellipse', { cx: 12, cy: 5, rx: 8, ry: 3 }],
    ['path', { d: 'M4 5v7c0 1.66 3.58 3 8 3s8-1.34 8-3V5' }],
    ['path', { d: 'M4 12v7c0 1.66 3.58 3 8 3s8-1.34 8-3v-7' }],
  ],
  bots: [
    ['rect', { x: 4, y: 7, width: 16, height: 13, rx: 2 }],
    ['path', { d: 'M12 7V4' }],
    ['path', { d: 'M9 12h.01M15 12h.01M9 16h6' }],
    ['path', { d: 'M2 12h2M20 12h2' }],
  ],
  system: [
    ['path', { d: 'M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3' }],
    ['path', { d: 'M1 14h6M9 8h6M17 16h6' }],
  ],
  external: [['path', { d: 'M7 17 17 7' }], ['path', { d: 'M7 7h10v10' }]],
  logout: [['path', { d: 'M18.36 6.64a9 9 0 1 1-12.73 0' }], ['path', { d: 'M12 2v10' }]],
};

function navIcon(name) {
  const parts = NAV_ICONS[name] || NAV_ICONS.control;
  const svg = s('svg', {
    viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': 1.7,
    'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true',
  });
  for (const [tag, attrs] of parts) svg.append(s(tag, attrs));
  return svg;
}

const NAV_GROUPS = [
  { id: 'control', label: '控制中心', icon: 'control', direct: true, sections: ['overview'] },
  { id: 'hot', label: '热搜管理', icon: 'hot', sections: ['hot-keywords', 'hot-categories'] },
  { id: 'rankings', label: '榜单管理', icon: 'rankings', sections: ['ranking-newcomer', 'ranking-channel', 'ranking-group', 'ranking-video'] },
  { id: 'collection', label: '运维管理', icon: 'collection', sections: ['user-list', 'collection', 'submission-queue', 'collection-items', 'reports', 'rule-center', 'discovery-metrics'] },
  { id: 'marketing', label: '营销管理', icon: 'marketing', sections: ['ad-slots', 'ads-list'] },
  { id: 'finance', label: '财务管理', icon: 'finance', sections: ['finance-overview', 'earning-rules', 'payments', 'withdrawals', 'transactions', 'payment-channels'] },
  { id: 'crawler', label: '任务管理', icon: 'crawler', sections: ['task-queue'] },
  { id: 'bots', label: 'BOT管理', icon: 'bots', sections: ['bots', 'sub-bots', 'cloned-bots'] },
  { id: 'system', label: '系统管理', icon: 'system', sections: ['system-settings', 'permissions', 'ranking', 'audit'] },
];

function refreshButton() {
  return button('刷新', async () => { refreshCounts(); await renderRoute(); });
}

function parseRoute() {
  const raw = location.hash.replace(/^#\/?/, '');
  const [id, qs] = raw.split('?');
  const normalizedId = (id === 'ads' || id === 'ads-review')
    ? 'ads-list'
    : id === 'ad-pricing'
      ? 'ad-slots'
      : id === 'crawler'
        ? 'task-queue'
        : id;
  const params = new URLSearchParams(qs || '');
  if (id === 'ads' || id === 'ads-review' || id === 'ads-list') {
    const legacyStatus = params.get('status');
    if (!legacyStatus) {
      if (id !== 'ads-list') params.set('status', 'pending_review');
    } else if (legacyStatus === 'pending') {
      params.set('status', 'pending_review');
    } else if (legacyStatus === 'approved') {
      params.set('status', 'active');
    }
  }
  const section = SECTIONS.find((sec) => sec.id === normalizedId) || SECTIONS[0];
  return { section, params };
}

function pageHead(section, actions = []) {
  const group = NAV_GROUPS.find((g) => g.sections.includes(section.id));
  const crumbs = group && !group.direct
    ? [h('span', { text: group.label }), h('span', { class: 'crumb-sep', text: '/' }), h('strong', { 'aria-current': 'page', text: section.label })]
    : [h('strong', { 'aria-current': 'page', text: section.label })];
  return h('div', { class: 'page-bar', tabindex: '-1' },
    h('nav', { class: 'crumbs', 'aria-label': '当前位置' }, crumbs),
    actions.length ? h('div', { class: 'row' }, actions) : null);
}

const LIST_SECTIONS = new Set([
  'user-list', 'ad-slots', 'ads-list', 'reports', 'content', 'keywords',
  'withdrawals', 'payments', 'transactions', 'audit',
  'task-queue', 'collection-items', 'bots', 'sub-bots',
  'hot-keywords', 'hot-categories',
  'ranking-newcomer', 'ranking-channel', 'ranking-group', 'ranking-video',
]);

function normalizeListBody(body) {
  body.querySelectorAll('.panel').forEach((panel) => {
    const frag = document.createDocumentFragment();
    for (const child of [...panel.children]) {
      if (!child.classList.contains('panel-head')) frag.append(child);
    }
    panel.replaceWith(frag);
  });
  body.querySelectorAll('.tiles').forEach((t) => t.remove());
}

function listShell(body, actions) {
  normalizeListBody(body);
  const tabs = body.querySelector(':scope > .tabs');
  let toolbar = body.querySelector(':scope > .toolbar');
  if (!toolbar && (tabs || actions.length)) {
    toolbar = h('div', { class: 'toolbar' });
    body.prepend(toolbar);
  }
  if (toolbar) {
    if (tabs) {
      tabs.remove();
      toolbar.prepend(tabs);
    }
    if (actions.length) {
      toolbar.append(h('span', { class: 'grow' }), ...actions);
    }
  }
  body.classList.add('list-layout');
  return body;
}

let renderSeq = 0;
let firstRoute = true;
async function renderRoute({ focus = false } = {}) {
  const main = $('#main');
  if (!main) return;
  const { section, params } = parseRoute();
  for (const a of document.querySelectorAll('.nav a')) {
    if (a.dataset.section === section.id) a.setAttribute('aria-current', 'page');
    else a.removeAttribute('aria-current');
  }
  if (firstRoute) firstRoute = false;
  else syncNavGroup(section.id);
  document.title = `${section.label} · ${brandState.name}运营后台`;
  const seq = ++renderSeq;
  if (focus || !main.childElementCount) main.replaceChildren(pageHead(section), h('p', { class: 'loading', text: '加载中…' }));
  try {
    const rendered = await section.render(params);
    if (seq !== renderSeq) return;
    let { body } = rendered;
    let actions = rendered.actions || [];
    if (LIST_SECTIONS.has(section.id)) {
      body = listShell(body, actions);
      actions = [];
    }
    main.replaceChildren(pageHead(section, actions), body);
  } catch (err) {
    if (seq !== renderSeq || err.status === 401) return;
    main.replaceChildren(pageHead(section), h('div', { class: 'error-panel' },
      h('p', { text: `加载失败：${errorMessage(err)}` }),
      h('button', { type: 'button', class: 'btn', text: '重试', onclick: () => renderRoute() })));
  }
  if (focus) $('#main .page-bar')?.focus();
}

function updateCounts(finance) {
  for (const el of document.querySelectorAll('.nav [data-count]')) {
    const n = Number(finance[el.dataset.count] || 0);
    el.hidden = n === 0;
    el.replaceChildren(h('span', { class: 'sr-only', text: '，待处理 ' }), fmtNum(n));
  }
}

async function refreshCounts() {
  try {
    const ov = await api('/api/admin/overview');
    updateCounts(ov.finance);
  } catch { /* the page itself reports errors */ }
}

// ============================================================================
// 热搜管理：热搜榜（词） / 内容分类
// ============================================================================


function hotWindowTabs(current, q = '') {
  const windows = [['today', '今天'], ['3d', '近三天'], ['7d', '近七天'], ['month', '近一月'], ['3m', '近三月']];
  const go = (code) => {
    const params = new URLSearchParams({ window: code });
    if (q) params.set('q', q);
    location.hash = `#hot-keywords?${params}`;
  };
  return h('div', { class: 'seg', role: 'tablist', 'aria-label': '热搜时间范围' },
    windows.map(([code, label]) => h('button', {
      type: 'button',
      'aria-pressed': String(code === current),
      onclick: () => go(code),
    }, label)));
}

async function renderHotKeywords(params) {
  const windowCode = params.get('window') || '3d';
  const q = (params.get('q') || '').trim();
  const data = await api(`/api/admin/hot-keywords?window=${encodeURIComponent(windowCode)}&limit=300&q=${encodeURIComponent(q)}`);
  const items = Array.isArray(data.items) ? data.items : [];
  const categories = Array.isArray(data.categories) ? data.categories.filter((c) => c.enabled !== false) : [];

  const saveMeta = async (item, patch) => {
    await api('/api/admin/hot-keywords', {
      method: 'POST',
      body: Object.assign({
        keyword: item.keyword,
        category_id: item.category_id == null ? null : Number(item.category_id),
        enabled: item.enabled !== false,
      }, patch),
    });
  };

  const move = async (from, to) => {
    const next = items.slice();
    const [row] = next.splice(from, 1);
    next.splice(to, 0, row);
    await api('/api/admin/hot-keywords/reorder', {
      method: 'POST', body: { keywords: next.map((item) => item.keyword) },
    });
    toast('热搜顺序已保存');
    await afterMutation();
  };

  const searchInput = h('input', { type: 'search', placeholder: '搜索热搜词', value: q, 'aria-label': '搜索热搜词' });
  const doSearch = () => {
    const next = searchInput.value.trim();
    location.hash = `#hot-keywords?window=${windowCode}${next ? '&q=' + encodeURIComponent(next) : ''}`;
  };
  searchInput.addEventListener('keydown', (e) => { if (e.key === 'Enter') doSearch(); });

  const catLabelFor = (item) => {
    if (item.category_id == null) return h('span', { class: 'muted', text: '未分类' });
    const cat = categories.find((c) => String(c.id) === String(item.category_id));
    const label = cat
      ? `${cat.emoji ? `${cat.emoji} ` : ''}${cat.name}`.trim()
      : (item.category_name || '未分类');
    return h('span', { class: 'chip', text: label });
  };

  const enabledFor = (item) => switchEl({
    checked: item.enabled !== false,
    label: `启用「${item.keyword}」`,
    onChange: async (next) => {
      await saveMeta(item, { enabled: next });
      toast(`「${item.keyword}」已${next ? '开启' : '关闭'}`);
      await afterMutation();
    },
  });

  const columns = [
    { label: '#', class: 'seq', render: (item) => String(items.indexOf(item) + 1) },
    {
      label: '热搜词',
      render: (item) => [
        h('b', { text: item.keyword }),
        item.managed ? h('span', { class: 'muted', text: ' · 已编排' }) : null,
      ],
    },
    { label: '搜索次数', num: true, class: 'col-count', render: (item) => fmtNum(item.count || 0) },
    { label: '内容分类', render: catLabelFor },
    { label: '状态', render: enabledFor },
  ];

  const table = dataTable({
    caption: '热搜词', rows: items, columns, empty: '暂无热搜词', selectable: false,
    tableClass: 'hot-table', dragSort: { onReorder: move },
  });

  const toolbar = h('div', { class: 'toolbar' },
    hotWindowTabs(windowCode, q),
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), searchInput),
    button('查找', doSearch, 'btn btn-sm btn-primary'));

  return { body: h('div', { class: 'stack' }, toolbar, table) };
}

async function renderHotCategories() {
  const data = await api('/api/admin/hot-categories');
  const cats = Array.isArray(data.categories) ? data.categories : [];

  const saveCategory = (cat, patch) => api('/api/admin/hot-categories', {
    method: 'POST',
    body: {
      slug: cat.slug,
      emoji: cat.emoji || '',
      name: cat.name,
      ...patch,
    },
  });

  const move = async (from, to) => {
    const next = cats.slice();
    const [row] = next.splice(from, 1);
    next.splice(to, 0, row);
    await api('/api/admin/hot-categories/reorder', {
      method: 'POST', body: { slugs: next.map((c) => c.slug) },
    });
    toast('分类顺序已保存');
    await afterMutation();
  };

  const deleteBtn = (c) => {
    const b = button('🗑️', async () => {
      const done = await formDialog({
        title: `删除分类「${c.name}」？`,
        description: '删除后从 Bot / MiniApp 发现页移除；该分类下的热搜词会变为「未分类」，不会留下引用。',
        submitLabel: '删除',
        tone: 'danger',
        onSubmit: () => api(`/api/admin/hot-categories/${encodeURIComponent(c.slug)}`, { method: 'DELETE' }),
      });
      if (done !== null) { toast(`已删除「${c.name}」`); await afterMutation(); }
    }, 'btn btn-sm btn-quiet cat-action-btn');
    b.title = '删除分类';
    b.setAttribute('aria-label', `删除分类 ${c.name}`);
    return b;
  };

  const enabledFor = (c) => switchEl({
    checked: c.enabled !== false,
    label: `启用分类「${c.name}」`,
    onChange: async (next) => {
      await saveCategory(c, { enabled: next });
      toast(`分类「${c.name}」已${next ? '开启' : '关闭'}`);
      await afterMutation();
    },
  });

  const inlineCell = (cat, field, value, { maxlength, label, multiline = false }) => {
    const cell = h('div', { class: 'inline-edit', title: `双击编辑${label}`, tabindex: '0', role: 'button' },
      multiline
        ? h('div', {}, h('b', { text: cat.name }), h('div', { class: 'muted', text: cat.slug }))
        : h('span', { text: value || '•' }));
    const start = () => {
      if (cell.querySelector('input')) return;
      const input = h('input', {
        type: 'text', class: 'inline-edit-input', value: value || '', maxlength,
        'aria-label': `编辑${label}`,
      });
      const finish = async (commit) => {
        if (!input.isConnected) return;
        const next = input.value.trim();
        if (!commit || next === (value || '')) { await afterMutation(); return; }
        if (field === 'name' && !next) { toast('名称不能为空', 'error'); await afterMutation(); return; }
        try {
          await saveCategory(cat, { [field]: next });
          toast(`已保存「${field === 'name' ? next : cat.name}」`);
        } catch (err) {
          toast(`保存失败：${errorMessage(err)}`, 'error');
        }
        await afterMutation();
      };
      let settled = false;
      input.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') { e.preventDefault(); if (!settled) { settled = true; finish(true); } }
        else if (e.key === 'Escape') { e.preventDefault(); if (!settled) { settled = true; finish(false); } }
      });
      input.addEventListener('blur', () => { setTimeout(() => { if (!settled) { settled = true; finish(true); } }, 0); });
      cell.replaceChildren(input);
      input.focus();
      input.select();
    };
    cell.addEventListener('dblclick', start);
    cell.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); start(); } });
    return cell;
  };

  const columns = [
    { label: '#', class: 'seq', render: (c) => String(cats.indexOf(c) + 1) },
    { label: '图标', render: (c) => inlineCell(c, 'emoji', c.emoji, { maxlength: 8, label: '图标' }) },
    { label: '名称', render: (c) => inlineCell(c, 'name', c.name, { maxlength: 20, label: '名称', multiline: true }) },
    { label: '状态', render: enabledFor },
    { label: '操作', class: 'tight', render: (c) => h('div', { class: 'row actions-nowrap cat-actions' }, deleteBtn(c)) },
  ];

  const table = dataTable({
    caption: '内容分类', rows: cats, columns, empty: '暂无分类', selectable: false,
    tableClass: 'cat-table', dragSort: { onReorder: move },
  });
  table.classList.add('cat-table-wrap');

  // 列表底部添加行：中心显示 +，点击后在行内输入新分类图标与名称。
  const addRowForm = (host, reset) => {
    const emojiInput = h('input', {
      type: 'text', class: 'cat-add-input cat-add-emoji', placeholder: '图标', maxlength: 8,
      'aria-label': '新分类图标',
    });
    const nameInput = h('input', {
      type: 'text', class: 'cat-add-input cat-add-name', placeholder: '名称', maxlength: 20,
      'aria-label': '新分类名称',
    });
    const save = async () => {
      const name = nameInput.value.trim();
      if (!name) { toast('名称不能为空', 'error'); nameInput.focus(); return; }
      try {
        await api('/api/admin/hot-categories', {
          method: 'POST',
          body: { emoji: emojiInput.value.trim(), name },
        });
        toast('已添加分类');
        await afterMutation();
      } catch (err) {
        toast(`保存失败：${errorMessage(err)}`, 'error');
      }
    };
    const form = h('form', {
      class: 'cat-add-form',
      onsubmit: (e) => { e.preventDefault(); run(e.submitter, save); },
    },
      emojiInput,
      nameInput,
      h('button', { type: 'submit', class: 'btn btn-sm btn-primary', title: '保存', 'aria-label': '保存分类', text: '✓' }),
      h('button', {
        type: 'button', class: 'btn btn-sm btn-quiet', title: '取消', 'aria-label': '取消添加', text: '✕',
        onclick: () => reset(),
      }));
    host.replaceChildren(form);
    emojiInput.focus();
  };

  const addRowContent = () => {
    const host = h('div', { class: 'cat-add-cell' });
    const reset = () => {
      const plus = h('button', {
        type: 'button', class: 'cat-add-plus', title: '添加分类', 'aria-label': '添加分类', text: '+',
        onclick: () => addRowForm(host, reset),
      });
      host.replaceChildren(plus);
    };
    reset();
    return host;
  };

  const tbody = table.querySelector('tbody');
  if (tbody) {
    const colCount = table.querySelectorAll('thead th').length || 1;
    tbody.append(h('tr', { class: 'cat-add-row' },
      h('td', { colspan: String(colCount) }, addRowContent())));
  } else {
    table.append(h('div', { class: 'cat-add-row cat-add-row-empty' }, h('div', { class: 'cat-add-cell' }, addRowContent())));
  }
  return { body: h('div', { class: 'stack' }, table) };
}

// ----------------------------------------------------------------------------
// 运维管理：用户 / 频道群组 / 内容索引 / 收录审核 / 处置风险 / 规则中心
// ----------------------------------------------------------------------------

const COLLECTION_KINDS = [
  ['all', '全部'], ['channel', '频道'], ['group', '群组'], ['video', '视频'],
  ['photo', '图片'], ['music', '音乐'], ['message', '消息'], ['bot', '机器人'], ['file', '文件'],
];

const PEER_KINDS = new Set(['all', 'channel', 'group']);
const KIND_ICONS = {
  channel: '📣', group: '👥', video: '🎬', photo: '🖼️',
  music: '🎧', message: '💬', bot: '🤖', file: '📁',
};

function infoDot(text) {
  const dot = h('button', { type: 'button', class: 'info-dot', 'aria-label': text, title: text, text: 'i' });
  dot.addEventListener('click', (e) => {
    e.preventDefault();
    e.stopPropagation();
    showTip(dot, text);
  });
  return dot;
}

// 悬浮帮助：鼠标移入/聚焦显示，移出/失焦隐藏（与 infoDot 的点击式提示并存）。
function helpTip(text) {
  const dot = h('button', { type: 'button', class: 'info-dot', 'aria-label': text, text: 'i' });
  const open = () => showTip(dot, text);
  const close = () => { const t = document.getElementById('ui-tip'); if (t) t.hidden = true; };
  dot.addEventListener('mouseenter', open);
  dot.addEventListener('focus', open);
  dot.addEventListener('mouseleave', close);
  dot.addEventListener('blur', close);
  return dot;
}

function showTip(anchor, text) {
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

function formCard(title, hint, children) {
  const body = Array.isArray(children) ? children : [children];
  return h('section', { class: 'form-card' },
    (title || hint)
      ? h('header', { class: 'form-card-head' },
        title ? h('h3', { text: title }) : null,
        hint ? h('p', { text: hint }) : null)
      : null,
    h('div', { class: 'form-grid' }, body.filter(Boolean)));
}

function formActions(children) {
  const items = Array.isArray(children) ? children : [children];
  return h('div', { class: 'form-actions' }, items.filter(Boolean));
}

function kpiRow(items) {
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

function segmented(options, current, onPick, label = '视图') {
  return h('div', { class: 'seg', role: 'tablist', 'aria-label': label }, options.map(([value, text]) => h('button', {
    type: 'button', 'aria-pressed': String(value === current),
    onclick: () => onPick(value),
  }, text)));
}

function switchEl({ checked, disabled = false, label = '', onChange }) {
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

function openDrawer(title, body, footer = null) {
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

function drawerEsc(e) { if (e.key === 'Escape') closeDrawer(); }

function closeDrawer() {
  document.querySelectorAll('.drawer, .drawer-backdrop').forEach((el) => el.remove());
  document.removeEventListener('keydown', drawerEsc);
}

function drawerSection(title, node) {
  return h('div', { class: 'drawer-section' }, h('h3', { text: title }), node);
}

const CONTENT_KINDS = [
  ['all', '全部内容'], ['video', '🎬 视频'], ['photo', '🖼️ 图片'],
  ['music', '🎧 音乐'], ['message', '💬 消息'], ['file', '📁 文件'],
];

const CONTENT_STATUS = VISIBILITY_STATUS_OPTIONS;

const CONTENT_SOURCES = [
  ['all', '全部类型'], ['channel', '📣 频道'], ['group', '👥 群组'],
];

async function renderCollectionItems(params) {
  return renderCollectionDocs(params);
}

async function renderCollectionDocs(params, opts = {}) {
  const isRanking = opts.board === 'video';
  const sectionId = isRanking ? 'ranking-video' : 'collection-items';
  let kind = params.get('kind') || 'all';
  let status = params.get('status') || 'all';
  if (status === 'active') status = 'indexed';
  let sourceKind = params.get('source_kind') || 'all';
  const channel = params.get('channel') || 'all';
  const source = params.get('source') || 'all';
  const category = params.get('category') || 'all';
  const resource = params.get('resource') || '';
  const q = params.get('q') || '';
  if (!CONTENT_KINDS.some(([v]) => v === kind)) kind = 'all';
  if (!isRanking && !CONTENT_STATUS.some(([v]) => v === status)) status = 'all';
  if (!CONTENT_SOURCES.some(([v]) => v === sourceKind)) sourceKind = 'all';

  const qs = new URLSearchParams({ kind, status, source_kind: sourceKind, channel, source, category, limit: '300' });
  if (resource) qs.set('resource', resource);
  if (q) qs.set('q', q);
  const data = await api(`/api/admin/collection-items?${qs.toString()}`);
  const items = Array.isArray(data.items) ? data.items : [];
  const categories = Array.isArray(data.categories) ? data.categories : [];

  const go = (patch) => {
    location.hash = hashFor(sectionId, {
      kind, status, source_kind: sourceKind, channel, source, category,
      resource: resource || null, q: q || null, ...patch,
    });
  };

  const typeCell = (r) => resourceCellView({
    kind: r.resource_kind || r.source_kind || '',
    title: r.resource_title || r.source_title || '',
    username: r.resource_username || r.source_username || '',
    id: r.resource_id ?? r.source_id,
    titleHref: hashFor('collection-items', { resource: r.resource_id ?? r.source_id }),
  });

  const contentCell = (r) => contentCellView({
    kind: r.kind,
    title: r.title || r.target,
    url: r.target,
    detail: r.detail || '',
  });

  const statusChip = (r) => lifecycleChip(r.lifecycle_status || r.content_status);

  const setDocStatus = (r, next) => api(`/api/admin/peers/${r.resource_id ?? r.source_id}/quick`, {
    method: 'POST',
    body: { doc_id: r.id, doc_status: next },
  });

  const table = dataTable({
    caption: isRanking ? '内容榜单' : '内容索引',
    rows: items,
    empty: '当前筛选条件下暂无内容索引。',
    columns: [
      { label: '渠道', render: (r) => channelCell(r, (ch) => go({ channel: ch })) },
      { label: '来源', render: (r) => sourceCell(r.submitted_by, r.source_profile, (uid) => go({ q: String(uid) })) },
      { label: '类型', render: typeCell },
      { label: '内容', render: contentCell },
      { label: '状态', render: statusChip },
      {
        label: '指标',
        render: (r) => h('div', { class: 'day-list' },
          h('span', { class: 'sub', text: `🔁 转发 ${fmtCompact(r.forwards || 0)}` }),
          h('span', { class: 'sub', title: r.reactions == null ? '表情数暂未采集' : '表情', text: `😀 表情 ${r.reactions == null ? '—' : fmtCompact(r.reactions)}` }),
          h('span', { class: 'sub', text: `💬 评论 ${fmtCompact(r.replies || 0)}` }),
          h('span', { class: 'sub', text: `👁 浏览 ${fmtCompact(r.metric || 0)}` })),
      },
      { label: '标记', render: (r) => markChips(r.marks) },
      {
        label: '操作',
        class: 'tight',
        render: (r) => indexSwitch({
          indexed: (r.lifecycle_status || r.content_status) === 'indexed',
          label: '内容索引开关',
          onChange: async (next) => {
            await setDocStatus(r, next);
            toast(next === 'indexed' ? '已索引' : '已隐藏');
            await afterMutation();
          },
        }),
      },
    ],
  });
  const filters = [
    filterSelectCompact('channel', channel, channelSelectOptions(data), '渠道', (v) => go({ channel: v })),
    filterSelectCompact('source', source, sourceSelectOptions(data), '来源', (v) => go({ source: v })),
    filterSelectCompact('source_kind', sourceKind, CONTENT_SOURCES, '类型', (v) => go({ source_kind: v })),
    filterSelectCompact('kind', kind, CONTENT_KINDS, '内容', (v) => go({ kind: v })),
  ];
  filters.push(filterSelectCompact('status', status, CONTENT_STATUS, '状态', (v) => go({ status: v })));
  filters.push(filterSelectCompact('category', category, categorySelectOptions(categories), '分类', (v) => go({ category: v })));
  return {
    body: h('div', { class: 'stack' },
      h('div', { class: 'toolbar list-toolbar' },
        ...filters,
        ...searchBar(q, '内容 / 资源 / @用户名 / ID / 受益人 / 机器人', (val) => go({ resource: null, q: val }))),
      table),
    actions: [],
  };
}

function resourceTier(row) {
  const t = String((row && row.tier) || 'D').toUpperCase();
  return ['G', 'F', 'E', 'D'].includes(t) ? t : 'D';
}

function selectMenu({ value, options, onChange, ariaLabel, className = '', width = null }) {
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

function filterSelect(name, value, options, label, onPick) {
  return selectMenu({ value, options, onChange: onPick, ariaLabel: label, className: 'filter-menu', width: 132 });
}

/* 6-selector toolbars: compact width (132 × 2/3). */
function filterSelectCompact(name, value, options, label, onPick) {
  return selectMenu({ value, options, onChange: onPick, ariaLabel: label, className: 'filter-menu', width: 88 });
}

async function renderCollection(params, opts = {}) {
  const board = opts.board || null;
  const isRanking = board === 'newcomer' || board === 'channel' || board === 'group';
  const sectionId = isRanking ? `ranking-${board}` : 'collection';
  let kind = params.get('kind') || 'all';
  const q = params.get('q') || '';
  let status = params.get('status') || 'all';
  if (status === 'active' || status === 'approved') status = 'indexed';
  const channel = params.get('channel') || 'all';
  const source = params.get('source') || 'all';
  const category = params.get('category') || 'all';
  if (!isRanking && !PEER_KINDS.has(kind)) return renderCollectionItems(params);
  if (board === 'channel') kind = 'channel';
  else if (board === 'group') kind = 'group';
  else if (!PEER_KINDS.has(kind)) kind = 'all';

  const qs = new URLSearchParams({ kind, status, q, channel, source, category, limit: '100' });
  if (board === 'newcomer') qs.set('tier', 'F');
  const data = await api(`/api/admin/peers/manage?${qs.toString()}`);
  const rows = Array.isArray(data.rows) ? data.rows : [];
  const categories = Array.isArray(data.categories) ? data.categories : [];

  const go = (patch) => {
    location.hash = hashFor(sectionId, {
      kind, q, status, channel, source, category, ...patch,
    });
  };

  const quick = (row, body) => api(`/api/admin/peers/${row.id}/quick`, { method: 'POST', body });

  const typeCell = (row) => resourceCellView({
    kind: row.kind,
    title: row.title,
    username: row.username,
    id: row.id,
    titleHref: hashFor('collection-items', { resource: row.id }),
  });

  const statusChip = (row) => lifecycleChip(row.lifecycle_status);

  // 评级只读：不再跳收录审核（已通过的行已退出审核工作台）。
  const ratingCell = (row) => {
    const tier = String(row.tier || '').toUpperCase();
    if (!tier) return h('span', { class: 'muted', text: '—' });
    return h('span', { class: `chip grade-${tier.toLowerCase()}`, text: `${tier}+ · ${row.doc_count ?? 0}条` });
  };

  const columns = [
    { label: '渠道', render: (row) => channelCell(row, (ch) => go({ channel: ch })) },
    { label: '来源', render: (row) => sourceCell(row.submitted_by, row.source_profile, (uid) => go({ q: String(uid) })) },
    { label: '类型', render: typeCell },
    { label: '人数', num: true, render: (row) => fmtCompact(row.member_count) },
    { label: '状态', render: statusChip },
    { label: '评级', render: ratingCell },
    { label: '分类', render: (row) => categoryChips(row.categories) },
    { label: '标记', render: (row) => markChips(row.marks) },
    {
      label: '操作',
      class: 'tight',
      render: (row) => indexSwitch({
        indexed: row.lifecycle_status === 'indexed',
        label: '频道/群组索引开关',
        onChange: async (next) => {
          await quick(row, { status: next });
          toast(next === 'indexed' ? '已索引' : '已隐藏');
          await afterMutation();
        },
      }),
    },
  ];

  const filters = [
    filterSelectCompact('channel', channel, channelSelectOptions(data), '渠道', (v) => go({ channel: v })),
    filterSelectCompact('source', source, sourceSelectOptions(data), '来源', (v) => go({ source: v })),
  ];
  // 频道/群组榜单本身就是单一类型：不再提供类型选择器；新秀榜单可混合频道/群组。
  if (board === 'newcomer' || !isRanking) {
    filters.push(filterSelectCompact('kind', kind, CONTENT_SOURCES, '类型', (v) => go({ kind: v })));
  }
  // 榜单与频道群组同源：状态默认全部（已索引/已隐藏），关掉开关后行保留并变「已隐藏」。
  filters.push(filterSelectCompact('status', status, VISIBILITY_STATUS_OPTIONS, '状态', (v) => go({ status: v })));
  filters.push(filterSelectCompact('category', category, categorySelectOptions(categories), '分类', (v) => go({ category: v })));
  const toolbar = h('div', { class: 'toolbar list-toolbar' },
    ...filters,
    ...searchBar(q, '频道 / 群组 / @用户名 / ID / 受益人 / 机器人', (val) => go({ q: val })));

  const table = dataTable({
    caption: isRanking ? ({ newcomer: '新秀榜单', channel: '频道榜单', group: '群组榜单' }[board] || '频道群组') : '频道群组',
    rows,
    columns,
    empty: '当前筛选条件下没有匹配的频道或群组。',
  });

  return { body: h('div', { class: 'stack' }, toolbar, table), actions: [] };
}

async function renderSubmissionQueue(params) {
  const status = params.get('status') || 'all';
  const kind = params.get('kind') || 'all';
  const channel = params.get('channel') || 'all';
  const category = params.get('category') || 'all';
  const peer = params.get('peer') || '';
  const q = params.get('q') || '';
  const qs = new URLSearchParams({ status, kind, channel, category, q, limit: '300' });
  if (peer) qs.set('peer', peer);
  const data = await api(`/api/admin/admission-reviews?${qs.toString()}`);
  const rows = Array.isArray(data.reviews) ? data.reviews : [];
  const categories = Array.isArray(data.categories) ? data.categories : [];

  const go = (patch) => {
    location.hash = hashFor('submission-queue', {
      status, kind, channel, category,
      peer: peer || null, q: q || null, ...patch,
    });
  };
  const reviewApi = (r, body) => api(`/api/admin/admission-reviews/${r.id}/review`, { method: 'POST', body });
  const gradeCell = (r) => {
    const t = String(r.tier || '').toUpperCase();
    if (!t) return h('span', { class: 'muted', text: '—' });
    return h('span', { class: `chip grade-${t.toLowerCase()}`, text: `${t}+` });
  };
  // 审核工单：AI 初筛与人工结论是同一张表（AI 预填、人工核对修改）。
  const MINOR_OPTIONS = [['none', '无'], ['possible', '可能'], ['likely', '高']];
  const LANG_OPTIONS = [['', '未判断'], ['zh', '中文'], ['en', '英文'], ['ru', '俄文'], ['ja', '日文'], ['ko', '韩文'], ['other', '其他']];
  const AI_VERDICT_LABEL = { accept: '建议通过', reject: '建议驳回', review: '需人工判断' };
  const FIELD_HELP = {
    类型: '频道 / 群组（由机器人侧强特征判定，可人工纠正）。',
    分类: '内容分类（收录时打标）；改动会立即写入该频道/群组。',
    语言: '内容主语言（AI 初筛或人工判断）。',
    网赌: '频道本身是网赌平台或推广网赌。',
    '诈骗 / 灰产': '诈骗、洗钱、跑分、黑产等。',
    其他违法: '毒品、武器、泄露数据等违法内容。',
    成人内容: '成人 / 色情内容标签（仅标签，成人内容本身允许）。',
    未成年风险: '涉未成年线索：无 / 可能 / 高。',
    驳回理由: '必填；会通过通知层推送给提交人。',
  };
  // 工单字段：human 覆盖优先，其次 AI 预填（AI 帮助人填表）。
  const workOrderValues = (r, human) => {
    const ai = r.ai_result && typeof r.ai_result === 'object' ? r.ai_result : {};
    return {
      language: human.language ?? ai.language ?? '',
      is_gambling: Boolean(human.is_gambling ?? ai.is_gambling),
      is_fraud: Boolean(human.is_fraud ?? ai.is_fraud),
      is_other_illegal: Boolean(human.is_other_illegal ?? ai.is_other_illegal),
      adult_content: Boolean(human.adult_content ?? ai.adult_content),
      minor_risk: human.minor_risk ?? ai.minor_risk ?? 'none',
      reason: human.reason ?? ai.reason ?? '',
    };
  };
  // 字段行：标题 + 帮助按钮 与 选择器 同一行（先标题后选择器）。
  const fieldRow = (label, helpText, control) => h('div', { class: 'workorder-field' },
    h('div', { class: 'workorder-label' },
      h('span', { text: label }),
      helpText ? helpTip(helpText) : null),
    h('div', { class: 'workorder-control' }, control));
  const workOrderEditor = (r, human, kindSelect, categorySelect, decisionNode = null) => {
    const values = workOrderValues(r, human);
    const grid = h('div', { class: 'workorder-grid' });
    const setValue = (key, v) => { values[key] = v; human[key] = v; };
    const langVal = values.language || '';
    const langOptions = LANG_OPTIONS.some(([v]) => v === langVal) || !langVal
      ? LANG_OPTIONS
      : [...LANG_OPTIONS, [langVal, langVal]];

    // 第 1 行：类型 | 分类（一行两个）
    grid.append(
      fieldRow('类型', FIELD_HELP['类型'], kindSelect),
      fieldRow('分类', FIELD_HELP['分类'], categorySelect),
    );
    // 第 2 行：语言 | 未成年风险（一行两个）
    grid.append(
      fieldRow('语言', FIELD_HELP['语言'], selectMenu({
        value: langVal, options: langOptions, ariaLabel: '语言',
        className: 'workorder-select', onChange: (v) => setValue('language', v),
      })),
      fieldRow('未成年风险', FIELD_HELP['未成年风险'], selectMenu({
        value: values.minor_risk, options: MINOR_OPTIONS, ariaLabel: '未成年风险',
        className: 'workorder-select', onChange: (v) => setValue('minor_risk', v),
      })),
    );
    // 第 3-4 行：四个风险开关（一行两个）
    for (const [key, label] of [
      ['is_gambling', '网赌'], ['is_fraud', '诈骗 / 灰产'],
      ['is_other_illegal', '其他违法'], ['adult_content', '成人内容'],
    ]) {
      const input = h('input', { type: 'checkbox', checked: values[key] });
      input.addEventListener('change', () => setValue(key, input.checked));
      grid.append(h('div', { class: 'workorder-toggle' },
        h('div', { class: 'workorder-label' },
          h('span', { text: label }), helpTip(FIELD_HELP[label] || '')),
        h('label', { class: 'switch', title: label }, input, h('span', { class: 'track' }))));
    }
    Object.assign(human, values);
    // 收录 / 驳回 紧跟在四个开关下方（原来「需人工判断」的位置）。
    if (decisionNode) grid.append(decisionNode);
    return h('div', { class: 'stack' }, grid);
  };

  // 两列信息网格（比纵向 kv 更省空间）。
  const infoGrid = (pairs) => h('div', { class: 'kv-grid' }, pairs.map(([k, v]) =>
    h('div', { class: 'kv-cell' }, h('span', { class: 'k', text: k }), h('div', { class: 'v' }, v))));

  // 初筛依据（按时间序：抓取 → 规则 → 样本 → 索引结果），平铺、卡片包装。
  const REASON_LABEL = {
    gambling: '网赌推广', fraud: '诈骗 / 洗钱', csam: '涉未成年', off_language: '非中文',
    policy: '违规', too_small: '规模太小', spam_directory: '导航刷量号', duplicate: '重复',
    pure_ad: '纯广告号', keyword_stuffing: '关键词堆砌', ai_gambling: '网赌（双模型）',
    ai_fraud: '诈骗 / 灰产（双模型）', ai_illegal: '违法（双模型）', needs_human: '需人工判断',
    csam_suspect: '疑似涉未成年',
    safety_redline: '安全红线', low_value_noise: '低质噪音', lure_ad: '引流广告',
    promotion: '推广广告', cross_posted_ad: '跨频道复制广告', hidden: '已隐藏',
  };
  const VERDICT_LABEL = { accept: '通过', reject: '拒绝', review: '需人工' };
  const basisCard = (icon, title, badge, body) => h('section', { class: 'basis-card' },
    h('header', { class: 'basis-head' },
      h('span', { class: 'basis-title' }, h('span', { class: 'basis-ico', text: icon }), h('b', { text: title })),
      badge || null),
    h('div', { class: 'basis-body' }, body));

  const basisSection = (r) => {
    const snap = r.snapshot && typeof r.snapshot === 'object' ? r.snapshot : {};
    const posts = Array.isArray(snap.sample_posts) ? snap.sample_posts : [];
    // 初筛依据的规则门禁 = 确定性规则层结论（snapshot.rule_gate，抓取时写入）；
    // 旧记录没有 rule_gate 时回退 peer_reviews（最新一次 curation 结论）。
    const ruleGate = r.rule_gate && typeof r.rule_gate === 'object' ? r.rule_gate : null;
    const rule = (ruleGate && Object.keys(ruleGate).length ? {
      verdict: ruleGate.verdict, reason_code: ruleGate.reason_code, note: ruleGate.note,
      checks: Array.isArray(ruleGate.checks) ? ruleGate.checks : [],
      source: 'rules', reviewed_at: null,
    } : null)
      || (r.rule_review && typeof r.rule_review === 'object' ? r.rule_review : null);
    const idx = r.index_counts && typeof r.index_counts === 'object' ? r.index_counts : null;
    const about = String(r.about || snap.about || '').trim();
    const member = snap.member_count ?? r.member_count;
    const online = r.online_count ?? snap.online_count ?? 0;
    const avgViews = r.avg_views ?? snap.avg_views ?? 0;
    const capturedAt = snap.captured_at || r.created_at;
    const cards = [];

    // ① 首屏抓取（t.me/s 镜像）
    cards.push(basisCard('🌐', '首屏抓取', h('span', { class: 'basis-meta' }, capturedAt ? time(capturedAt) : ''),
      h('div', { class: 'stack-sm' },
        about
          ? h('p', { class: 'basis-about', text: about.length > 260 ? `${about.slice(0, 260)}…` : about })
          : h('p', { class: 'muted', text: '暂无简介' }),
        h('div', { class: 'basis-facts' },
          h('div', { class: 'basis-fact' }, h('span', { class: 'k', text: '成员' }), h('b', { text: fmtCompact(member) })),
          h('div', { class: 'basis-fact' }, h('span', { class: 'k', text: '在线' }), h('b', { text: online ? fmtCompact(online) : '—' })),
          h('div', { class: 'basis-fact' }, h('span', { class: 'k', text: '平均浏览' }), h('b', { text: avgViews ? fmtCompact(avgViews) : '—' })),
        ))));

    // ② 规则门禁（确定性规则层：结论 + 逐项打分依据）
    if (rule) {
      const v = String(rule.verdict || '');
      const tone = v === 'accept' ? 'good' : v === 'reject' ? 'bad' : 'warn';
      const reason = REASON_LABEL[rule.reason_code] || rule.reason_code || '';
      const checks = Array.isArray(rule.checks) ? rule.checks : [];
      cards.push(basisCard('⚖️', '规则门禁',
        h('span', { class: `chip ${tone}`, text: VERDICT_LABEL[v] || v || '—' }),
        h('div', { class: 'stack-sm' },
          reason ? h('div', { class: 'basis-row' }, h('span', { class: 'k', text: '命中' }), h('b', { text: reason })) : null,
          rule.note ? h('p', { class: 'basis-note', text: rule.note }) : null,
          checks.length ? h('div', { class: 'rule-checks' }, checks.map((c) => h('div', { class: `rule-check${c.hit ? ` is-hit ${tone}` : ''}` },
            h('span', { class: 'rc-label', text: c.label || c.key || '' }),
            h('b', { class: 'rc-value', text: c.value || '' }),
            c.threshold ? h('span', { class: 'rc-threshold', text: `阈值 ${c.threshold}` }) : null))) : null,
          h('div', { class: 'basis-row' }, h('span', { class: 'k', text: '来源' }),
            h('span', { text: { rules: '规则', ai: 'AI', admin: '人工' }[rule.source] || rule.source || '—' }),
            h('span', { class: 'muted' }, rule.reviewed_at ? [' · ', time(rule.reviewed_at)] : '')))));
    } else {
      cards.push(basisCard('⚖️', '规则门禁', null, h('p', { class: 'muted', text: '暂无规则门禁记录（仅用户提交或尚未抓取）' })));
    }

    // ③ 首屏样本帖（规则 / AI 的输入，8 条）
    cards.push(basisCard('🧾', '首屏样本帖', h('span', { class: 'basis-meta', text: posts.length ? `${posts.length} 条` : '' }),
      posts.length
        ? h('ol', { class: 'sample-list' }, posts.map((p, i) => h('li', { class: 'sample-item' },
          h('span', { class: 'sample-no', text: String(i + 1) }),
          h('span', { class: 'sample-body', text: p.body || '' }),
          h('span', { class: 'sample-meta' }, `👁 ${fmtCompact(p.views || 0)}`, p.published_at ? [' · ', time(p.published_at)] : ''))))
        : h('p', { class: 'muted', text: '暂无样本帖（尚未抓取首屏）' })));

    // ④ 索引结果（卡片 / 入库 / 隐藏）
    if (idx) {
      const byReason = idx.by_reason && typeof idx.by_reason === 'object' ? idx.by_reason : {};
      const reasonChips = Object.entries(byReason).map(([k, n]) =>
        h('span', { class: 'chip', text: `${REASON_LABEL[k] || k} ${n}` }));
      cards.push(basisCard('🗂', '索引结果',
        h('span', { class: `chip ${idx.hidden ? 'warn' : 'good'}`, text: idx.hidden ? `隐藏 ${idx.hidden}` : '已索引' }),
        h('div', { class: 'stack-sm' },
          h('div', { class: 'basis-facts' },
            h('div', { class: 'basis-fact' }, h('span', { class: 'k', text: '入库' }), h('b', { text: fmtCompact(idx.total || 0) })),
            h('div', { class: 'basis-fact' }, h('span', { class: 'k', text: '已索引' }), h('b', { text: fmtCompact(idx.indexed || 0) })),
            h('div', { class: 'basis-fact' }, h('span', { class: 'k', text: '已隐藏' }), h('b', { text: fmtCompact(idx.hidden || 0) })),
          ),
          reasonChips.length ? h('div', { class: 'row' }, reasonChips) : null)));
    }
    // ⑤ 统一标注（Annotation Layer：来源 + 版本 + 置信度 + 证据；可人工改的布尔标注点击即翻转）
    const anns = Array.isArray(r.annotations) ? r.annotations : [];
    if (anns.length) {
      const HUMAN_BOOL_KEYS = new Set([
        'adult', 'gambling', 'fraud', 'keyword_stuffing', 'low_quality', 'ad', 'illegal',
        'impersonation', 'lure', 'duplicate', 'off_language', 'too_small', 'spam_directory',
        'pure_ad', 'needs_human',
      ]);
      const fmtVal = (v) => (Array.isArray(v) ? v.join(', ') : typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v));
      const fmtEv = (ev) => (ev && typeof ev === 'object'
        ? Object.entries(ev).map(([k, v]) => `${k}=${typeof v === 'object' && v !== null ? JSON.stringify(v) : v}`).join(' · ')
        : '');
      const annRow = (a) => {
        const editable = HUMAN_BOOL_KEYS.has(a.key) && typeof a.value === 'boolean';
        const meta = `${a.source || 'rule'}${a.source_version ? '@' + a.source_version : ''} · 置信 ${a.confidence != null ? Number(a.confidence).toFixed(2) : '—'}${fmtEv(a.evidence) ? ' · ' + fmtEv(a.evidence) : ''}`;
        const valueNode = editable
          ? h('button', {
              type: 'button', class: 'chip is-click', title: '点击切换（人工修正，source=human）',
              onclick: async () => {
                try {
                  const resp = await api('/api/admin/annotations', {
                    method: 'POST',
                    body: { subject_type: 'peer', subject_id: String(r.chat_id), key: a.key, value: !a.value },
                  });
                  r.annotations = Array.isArray(resp.annotations) ? resp.annotations : r.annotations;
                  toast(`已人工更新标注 ${a.key}`);
                  openDetail(r);
                } catch (err) {
                  toast(`保存失败：${errorMessage(err)}`);
                }
              },
            }, `${a.key} = ${fmtVal(a.value)}`)
          : h('span', { class: `chip${a.value === true ? ' warn' : ''}`, text: `${a.key} = ${fmtVal(a.value)}` });
        return h('div', { class: 'basis-row' }, valueNode, h('span', { class: 'muted', text: ` ${meta}` }));
      };
      cards.push(basisCard('🏷', '统一标注（Annotation）', h('span', { class: 'basis-meta', text: `${anns.length} 条 active` }),
        h('div', { class: 'stack-sm' }, anns.map(annRow))));
    }
    return h('div', { class: 'basis-stack' }, cards);
  };

  const openDetail = (r) => {
    const caps = Array.isArray(r.capabilities) ? r.capabilities : [];
    const human = r.human_result && typeof r.human_result === 'object' ? { ...r.human_result } : {};
    const capTip = caps.length ? caps.map((c) => `${c.on ? '✅' : '⛔'} ${c.label}`).join('\n') : '暂无已接入能力';
    const pending = ['pending_review', 'pending_rating'].includes(r.lifecycle_status);
    // 驳回理由：制式标准理由选择器；选「其他」时补一行自定义说明。
    const REJECT_REASONS = [
      ['', '请选择驳回理由'],
      ['违规内容', '违规内容（色情 / 暴力 / 违法）'],
      ['网赌诈骗', '网赌 / 诈骗 / 灰产'],
      ['涉未成年', '涉未成年风险'],
      ['广告引流', '广告引流 / 刷量'],
      ['低质重复', '低质 / 重复 / 关键词堆砌'],
      ['非中文', '非中文内容'],
      ['规模不足', '规模不足 / 信息不完整'],
      ['其他', '其他（手动填写）'],
    ];
    let rejectReason = '';
    const rejectOtherField = h('textarea', { class: 'input', name: 'note', rows: '2', placeholder: '请填写具体驳回原因（会推送给提交人）' });
    // 审核备注：预填 AI 的结论/理由（= AI 的审核备注），人工可改。
    const aiNote = (() => {
      const ai = r.ai_result && typeof r.ai_result === 'object' ? r.ai_result : {};
      const v = ai.verdict ? (AI_VERDICT_LABEL[ai.verdict] || String(ai.verdict)) : '';
      const reason = ai.reason ? String(ai.reason) : '';
      const parts = [v, reason].filter(Boolean);
      return parts.join(' · ');
    })();
    const reviewNoteField = h('textarea', {
      class: 'input', name: 'review_note', rows: '2',
      placeholder: '审核备注（可选，仅存档）',
      value: human.reason || aiNote,
    });
    const rejectReasonSelect = selectMenu({
      value: '',
      options: REJECT_REASONS,
      ariaLabel: '驳回理由',
      className: 'workorder-select',
      onChange: (v) => {
        rejectReason = v === '其他' ? '' : v;
        if (rejectOtherField.parentElement) rejectOtherField.parentElement.style.display = v === '其他' ? '' : 'none';
      },
    });
    const kindSelect = selectMenu({
      value: r.kind === 'group' ? 'group' : 'channel',
      options: [['channel', '📣 频道'], ['group', '👥 群组']],
      ariaLabel: '类型', className: 'workorder-select',
    });
    const currentCategory = Array.isArray(r.categories) && r.categories.length ? String(r.categories[0].id ?? '') : '';
    const categorySelect = selectMenu({
      value: currentCategory,
      options: [['', '未分类'], ...categories.map((c) => [String(c.id), `${c.emoji || ''} ${c.name}`])],
      ariaLabel: '分类', className: 'workorder-select',
      onChange: async (v) => {
        await api(`/api/admin/peers/${r.chat_id}/quick`, { method: 'POST', body: { hot_category_id: v ? Number(v) : null } });
        toast('分类已更新');
      },
    });
    // 审核结论：收录 / 驳回 = 占满整行的互斥分段按钮；驳回→驳回理由，收录→审核备注。
    const decisionWrap = h('div', { class: 'workorder-decision-block' });
    let decisionMode = 'approve';
    const renderDecision = (mode) => {
      decisionMode = mode;
      const noteBlock = mode === 'reject'
        ? h('div', { class: 'stack' },
          fieldRow('驳回理由', FIELD_HELP['驳回理由'], rejectReasonSelect),
          h('label', { class: 'field', style: { display: 'none' } },
            h('span', { text: '具体原因（必填，会推送给提交人）' }), rejectOtherField))
        : h('label', { class: 'field' },
          h('span', { class: 'row actions-nowrap' }, h('span', { text: '审核备注（可选，仅存档）' })),
          reviewNoteField);
      decisionWrap.replaceChildren(
        h('div', { class: `workorder-decision is-full ${mode === 'approve' ? 'is-approve' : 'is-reject'}` },
          segmented([['approve', '收录'], ['reject', '驳回']], mode, (v) => renderDecision(v), '审核结论')),
        noteBlock,
      );
    };
    renderDecision(decisionMode);
    const applyBtn = button('应用', async () => {
      if (!pending) { toast('该记录已处理'); return; }
      const approve = decisionMode === 'approve';
      const note = approve
        ? reviewNoteField.value.trim()
        : (rejectReason === '其他' ? rejectOtherField.value.trim() : rejectReason);
      if (!approve && !note) { toast('请选择驳回理由'); return; }
      const kind = kindSelect.querySelector('.select-menu-label')?.textContent?.includes('群组') ? 'group' : 'channel';
      const body = { approve, note, human_result: human, corrected_kind: kind || r.kind };
      await reviewApi(r, body);
      toast(approve ? '已收录（F）' : '已驳回');
      await afterMutation();
    }, 'btn btn-primary');
    // 抽屉按时间序：提交信息 → 初筛依据（抓取→规则→样本→索引） → 审核工单（含收录/驳回） → 底部应用。
    openDrawer(r.chat_title || r.chat_username || `#${r.id}`, h('div', { class: 'stack' },
      infoGrid([
        ['提交时间', time(r.created_at)],
        ['等待时长', `${(r.wait_hours || 0).toFixed(1)} 小时`],
        ['机器人管理员', r.live_bot_admin ? '✅' : '❌'],
        ['机器人能力', caps.length
          ? h('span', { class: 'row actions-nowrap' },
            h('span', { text: `${caps.filter((c) => c.on).length}/${caps.length}` }),
            helpTip(capTip))
          : '—'],
        // 待审核时不显示审核备注/审核时间（与下方可编辑备注重复，且必为空）；已处理时保留只读记录。
        ...(pending ? [] : [
          ['审核结论', lifecycleChip(r.lifecycle_status)],
          ['评级', gradeCell(r)],
          ['审核备注', r.review_note || '—'],
          ['审核时间', r.reviewed_at ? time(r.reviewed_at) : '—'],
        ]),
      ]),
      basisSection(r),
      pending ? workOrderEditor(r, human, kindSelect, categorySelect, decisionWrap) : null,
    ), pending ? h('div', { class: 'drawer-actions' }, applyBtn) : null);
  };
  const columns = [
    { label: '渠道', render: (r) => channelCell(r, (ch) => go({ channel: ch })) },
    { label: '来源', render: (r) => sourceCell(r.submitted_by, r.source_profile, (uid) => go({ q: String(uid) })) },
    {
      label: '类型',
      render: (r) => resourceCellView({
        kind: r.kind,
        title: r.chat_title,
        username: r.chat_username || '',
        id: r.chat_id,
        titleHref: hashFor('collection-items', { resource: r.chat_id }),
      }),
    },
    { label: '人数', num: true, render: (r) => fmtCompact(r.member_count) },
    { label: '状态', render: (r) => lifecycleChip(r.lifecycle_status) },
    { label: '评级', render: (r) => gradeCell(r) },
    { label: '分类', render: (r) => categoryChips(r.categories) },
    { label: '标记', render: (r) => markChips(r.marks) },
    { label: '查看', class: 'tight', render: (r) => h('a', { href: '#', class: 'link-quiet', text: '查看', onclick: (e) => { e.preventDefault(); openDetail(r); } }) },
  ];
  const toolbar = h('div', { class: 'toolbar list-toolbar' },
    filterSelectCompact('channel', channel, channelSelectOptions(data), '渠道', (v) => go({ channel: v })),
    filterSelectCompact('kind', kind, CONTENT_SOURCES, '类型', (v) => go({ kind: v })),
    filterSelectCompact('status', status, ADMISSION_STATUS_OPTIONS, '状态', (v) => go({ status: v })),
    filterSelectCompact('category', category, categorySelectOptions(categories), '分类', (v) => go({ category: v })),
    peer ? h('button', { type: 'button', class: 'chip', title: '清除资源筛选', text: `资源 #${peer} ×`, onclick: () => go({ peer: null }) }) : null,
    ...searchBar(q, '机器人 / 用户 / 频道 / 群组（名称或 ID）', (val) => go({ q: val, peer: null })));
  const table = dataTable({ caption: '收录审核', rows, columns, empty: '当前筛选条件下没有审核记录。' });
  return { body: h('div', { class: 'stack' }, toolbar, table), actions: [] };
}

function weightInput(name, label, value, help) {
  return h('label', { class: 'field' },
    h('span', { text: label }),
    h('input', { type: 'number', name, min: '0', step: '0.01', value: value == null ? '' : String(value) }),
    help ? h('small', { class: 'help', text: help }) : null);
}

function weightPanel(title, key, keys, section, hint) {
  return panel(title, h('div', { class: 'stack' },
    keys.map(([field, label, fallback]) => weightInput(
      `${key}.${field}`, label, section[field] ?? fallback,
      ['freshness_half_life_hours', 'window_days'].includes(field) ? '' : '同一榜内各项之和应为 1.00',
    )),
  ), { hint });
}

function ruleTabs(tab) {
  return segmented([
    ['admission', '收录规则'],
    ['takedown', '下架规则'],
    ['hit', '命中规则'],
  ], tab, (v) => { location.hash = hashFor('rule-center', { tab: v }); }, '规则类型');
}

function inlineRuleInput(label, name, value, step = '0.01') {
  return h('label', { class: 'rule-param' },
    h('span', { text: label }),
    h('input', { type: 'number', name, min: '0', step, value: value == null ? '' : String(value) }));
}

async function renderAdmissionRules() {
  const data = await api('/api/admin/algorithm-weights');
  const w = data.weights || {};
  const channel = w.channel || {};
  const group = w.group || {};
  const video = w.video || {};
  const newcomer = w.newcomer || {};
  const thresholds = w.thresholds || {};
  const form = h('form', {
    class: 'stack',
    onsubmit: async (e) => {
      e.preventDefault();
      const n = (name) => Number(form.elements.namedItem(name)?.value || 0);
      const body = { weights: {
        version: 1,
        channel: { quality: n('channel.quality'), freshness: n('channel.freshness'), tgcred_share: n('channel.tgcred_share'), freshness_half_life_hours: n('channel.freshness_half_life_hours') },
        group: { online: n('group.online'), activity: n('group.activity'), freshness: n('group.freshness'), freshness_half_life_hours: n('group.freshness_half_life_hours') },
        video: { quality: n('video.quality'), engagement: n('video.engagement') },
        newcomer: { recency: n('newcomer.recency'), quality: n('newcomer.quality'), tgcred_share: n('newcomer.tgcred_share'), window_days: n('newcomer.window_days') },
        thresholds: {
          group_min_members: Math.round(n('thresholds.group_min_members')),
          channel_min_members: Math.round(n('thresholds.channel_min_members')),
          newcomer_min_members: Math.round(n('thresholds.newcomer_min_members')),
        },
      } };
      try {
        await api('/api/admin/algorithm-weights', { method: 'POST', body });
        toast('收录规则已保存');
        await afterMutation();
      } catch (err) { toast(`保存失败：${errorMessage(err)}`); }
    },
  });
  const rows = [
    { key: 'channel', title: '频道榜', hint: 'score = 质量 × 质量权重 + 更新 × 更新权重', fields: [
      ['quality', '质量分权重', 0.6, channel.quality, '0.01'],
      ['freshness', '更新权重', 0.4, channel.freshness, '0.01'],
      ['tgcred_share', '质量分内 TGCred 占比', 0.2, channel.tgcred_share, '0.01'],
      ['freshness_half_life_hours', '更新半衰期（小时）', 72, channel.freshness_half_life_hours, '1'],
    ] },
    { key: 'group', title: '群组榜', hint: '在线 + 活跃用户 + 最近活跃', fields: [
      ['online', '在线权重', 0.5, group.online, '0.01'],
      ['activity', '活跃权重', 0.35, group.activity, '0.01'],
      ['freshness', '新鲜度权重', 0.15, group.freshness, '0.01'],
      ['freshness_half_life_hours', '活跃半衰期（小时）', 168, group.freshness_half_life_hours, '1'],
    ] },
    { key: 'video', title: '视频榜', hint: '视频质量 + 浏览/转发/点击互动', fields: [
      ['quality', '内容质量权重', 0.6, video.quality, '0.01'],
      ['engagement', '互动权重', 0.4, video.engagement, '0.01'],
    ] },
    { key: 'newcomer', title: '新秀榜', hint: '收录时间窗 + 内容评级', fields: [
      ['recency', '收录时间权重', 0.4, newcomer.recency, '0.01'],
      ['quality', '评级权重', 0.6, newcomer.quality, '0.01'],
      ['tgcred_share', '评级内 TGCred 占比', 0.3, newcomer.tgcred_share, '0.01'],
      ['window_days', '新秀窗口（天）', 30, newcomer.window_days, '1'],
    ] },
    { key: 'thresholds', title: '准入门槛', hint: '审核通过时按这些门槛决定进入哪些榜；未达门槛的申请仍保留在收录列表。', fields: [
      ['group_min_members', '群组最低成员数', 50, thresholds.group_min_members, '1'],
      ['channel_min_members', '频道最低成员数', 100, thresholds.channel_min_members, '1'],
      ['newcomer_min_members', '新秀最低成员数', 50, thresholds.newcomer_min_members, '1'],
    ] },
  ];
  const table = dataTable({
    caption: '收录规则', rows, selectable: false, empty: '暂无收录规则。',
    columns: [
      { label: '规则', class: 'tight', render: (row) => h('div', { class: 'row' }, h('b', { text: row.title }), infoDot(row.hint)) },
      { label: '参数', render: (row) => h('div', { class: 'rule-params' }, row.fields.map(([field, label, fallback, value, step]) => inlineRuleInput(label, row.key === 'thresholds' ? `thresholds.${field}` : `${row.key}.${field}`, value ?? fallback, step))) },
    ],
  });
  form.append(table);
  const toolbar = h('div', { class: 'toolbar list-toolbar' },
    ruleTabs('admission'), h('span', { class: 'grow' }),
    h('button', { type: 'button', class: 'btn btn-sm btn-primary', text: '保存', onclick: () => form.requestSubmit() }));
  return { actions: [], body: h('div', { class: 'stack' }, toolbar, form) };
}

// ---------------------------------------------------------------------------- rule center

async function renderRuleCenter(params) {
  const valid = ['admission', 'takedown', 'hit'];
  const tab = valid.includes(params.get('tab')) ? params.get('tab') : 'admission';
  if (tab === 'takedown') return renderTakedownRules(params);
  if (tab === 'hit') return renderHitRules(params);
  return renderAdmissionRules(params);
}

// ----------------------------------------------------------------------------
// 财务管理
// ----------------------------------------------------------------------------

async function renderFinanceOverview() {
  const [ov, txs] = await Promise.all([
    api('/api/admin/overview'),
    api('/api/admin/transactions?limit=20').catch(() => []),
  ]);
  const f = ov.finance || {};
  return {
    actions: [refreshButton()],
    body: h('div', { class: 'stack' },
      h('div', { class: 'tiles' },
        tile('推广金余额', money(f.total_ad_balance_cents), '广告主尚未消耗的预付款'),
        tile('群主收益余额', money(f.total_earning_balance_cents), '可提现或兑换，属于应付款'),
        tile('累计充值', money(f.total_recharged_cents)),
        tile('今日广告消耗', money(f.ad_spend_cents || f.ad_spend_today_cents), '按 UTC 自然日'),
        tile('待打款提现', fmtNum(f.pending_withdrawals), f.pending_withdrawals ? `合计 ${money(f.pending_withdrawal_cents)}` : '没有待处理')),
      h('h2', { class: 'group-title', text: '资金入口' }),
      h('div', { class: 'row' },
        h('a', { class: 'btn', href: hashFor('withdrawals', { status: 'pending' }), text: '提现管理' }),
        h('a', { class: 'btn', href: hashFor('payments'), text: '订单详情' }),
        h('a', { class: 'btn', href: hashFor('user-list'), text: '用户列表' }),
        h('a', { class: 'btn', href: hashFor('transactions'), text: '收支明细' })),
      panel('最近流水', dataTable({
        caption: '最近流水', rows: Array.isArray(txs) ? txs : [], columns: txColumns(true), empty: '还没有流水。',
      }), { hint: '充值、广告消耗、群分成、提现冻结/退回与余额兑换都在这里汇总。' })),
  };
}

async function renderTransactions() {
  const txs = await api('/api/admin/transactions?limit=500');
  return {
    actions: [refreshButton()],
    body: dataTable({
      caption: '全站收支明细', rows: Array.isArray(txs) ? txs : [], columns: txColumns(true), empty: '还没有流水。',
    }),
  };
}

// ----------------------------------------------------------------------------
// 任务管理：用户搜索任务队列
// ----------------------------------------------------------------------------

async function renderTaskQueue(params) {
  const status = params.get('status') || 'all';
  const source = params.get('source') || 'all';
  const q = params.get('q') || '';
  const qs = new URLSearchParams({ status, source, q, limit: '300' });
  const data = await api(`/api/admin/search-tasks?${qs.toString()}`);
  const tasks = Array.isArray(data.tasks) ? data.tasks : [];
  const go = (patch) => { location.hash = hashFor('task-queue', { status, source, q, ...patch }); };
  const search = h('input', {
    type: 'search', value: q, placeholder: '关键词 / 用户 / 群名 / Bot',
    'aria-label': '搜索任务',
  });
  search.addEventListener('keydown', (e) => { if (e.key === 'Enter') go({ q: search.value.trim() }); });

  const openDetail = async (t) => {
    let events = [];
    try {
      const d = await api(`/api/admin/search-tasks/${t.id}/events`);
      events = Array.isArray(d.events) ? d.events : [];
    } catch { /* keep empty timeline */ }
    openDrawer(`搜索任务 #${t.id}`, h('div', { class: 'stack' },
      drawerSection('任务信息', kv([
        ['发起时间', time(t.created_at)],
        ['来源', `${LABELS.searchSource[t.entry_kind] || t.entry_kind}${t.bot_username ? ` · @${t.bot_username}` : ''}`],
        ['场景', t.chat_title || (t.chat_id ? String(t.chat_id) : '—')],
        ['用户', t.tg_user_id ? `${t.user_name || '—'} · ${t.tg_user_id}` : (t.user_name || '—')],
        ['关键词', t.keyword],
        ['筛选条件', JSON.stringify(t.filters || {})],
        ['状态', LABELS.searchTaskState[t.status]?.[0] || t.status],
        ['耗时', `${fmtNum(t.latency_ms || 0)} ms`],
        ['结果数', fmtNum(t.result_count || 0)],
        ['交互次数', fmtNum(t.interaction_count || 0)],
        ['过期时间', t.expires_at ? time(t.expires_at) : '—'],
      ])),
      drawerSection('交互事件', events.length
        ? h('div', { class: 'stack' }, events.map((e) => h('div', { class: 'cell-main' },
          h('b', { text: e.kind }),
          h('span', { class: 'sub wrap-anywhere', text: JSON.stringify(e.payload || {}) }),
          h('span', { class: 'sub', text: fmtTime(e.created_at) }))))
        : h('p', { class: 'muted', text: '暂无交互事件（Bot 内联结果蓝字链接点击不可观测）' })),
    ));
  };

  const toolbar = h('div', { class: 'toolbar list-toolbar' },
    filterSelect('status', status, [['all', '全部状态'], ['running', '进行中'], ['done', '完成'], ['failed', '失败']], '状态', (v) => go({ status: v })),
    filterSelect('source', source, [['all', '全部来源'], ['bot_private', 'Bot 私聊'], ['bot_group', 'Bot 群内'], ['miniapp', 'MiniApp']], '来源', (v) => go({ source: v })),
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), search),
    button('搜索', () => go({ q: search.value.trim() }), 'btn btn-sm btn-primary'),
    refreshButton());

  const table = dataTable({
    caption: '任务队列',
    rows: tasks,
    empty: '暂无搜索任务。',
    columns: [
      { label: '发起时间', class: 'tight', render: (t) => time(t.created_at) },
      {
        label: '来源',
        render: (t) => h('div', { class: 'cell-main' },
          h('b', { text: LABELS.searchSource[t.entry_kind] || t.entry_kind }),
          h('span', { text: t.bot_username ? `@${t.bot_username}` : (t.chat_title || '—') })),
      },
      {
        label: '发起用户',
        render: (t) => (t.tg_user_id
          ? h('div', { class: 'cell-main' }, h('b', { text: t.user_name || '—' }), h('span', { class: 'mono', text: String(t.tg_user_id) }))
          : h('span', { class: 'muted', text: '—' })),
      },
      { label: '关键词', render: (t) => h('span', { class: 'wrap-anywhere', text: t.keyword }) },
      {
        label: '状态',
        render: (t) => h('div', { class: 'cell-main' },
          badge(LABELS.searchTaskState, t.status),
          t.error ? h('span', { class: 'sub wrap-anywhere', text: t.error }) : null),
      },
      { label: '耗时', num: true, class: 'tight', render: (t) => `${fmtNum(t.latency_ms || 0)} ms` },
      { label: '结果', num: true, class: 'tight', render: (t) => fmtNum(t.result_count || 0) },
      { label: '操作', class: 'tight', render: (t) => button('详情', () => openDetail(t), 'btn btn-sm') },
    ],
  });
  return { body: h('div', {}, toolbar, table), actions: [] };
}

// ----------------------------------------------------------------------------
// 系统管理
// ----------------------------------------------------------------------------

async function renderSystemSettings() {
  const [health, ov, brandRes, notifyRes] = await Promise.all([
    api('/api/health').catch(() => ({ status: 'error' })),
    api('/api/admin/overview'),
    api('/api/admin/brand').catch(() => ({ brand: {} })),
    api('/api/admin/notify-templates').catch(() => ({ templates: [] })),
  ]);
  const m = ov.metrics || {};
  const brand = brandRes.brand || {};
  const saveBrand = async (e, form) => {
    e.preventDefault();
    const val = (n) => String(form.elements.namedItem(n)?.value || '').trim();
    try {
      const res = await api('/api/admin/brand', {
        method: 'POST',
        body: {
          name: val('brand_name'),
          latin: val('brand_latin'),
          official_channel: val('brand_official_channel'),
          backup_bot: val('brand_backup_bot'),
          menu_button: val('brand_menu_button'),
        },
      });
      applyBrandChrome(res?.brand);
      toast('品牌配置已保存，Bot 立即生效');
      await afterMutation();
    } catch (err) {
      toast(`保存失败：${errorMessage(err)}`);
    }
  };
  const brandForm = h('form', { class: 'stack', onsubmit: (e) => saveBrand(e, brandForm) },
    formCard('品牌变量', 'Bot 页面文案、菜单模板与后台壳层统一读取这里的配置；字段留空恢复默认值。菜单文本支持占位：{brand} 品牌名 · {latin} 英文名 · {channel} 官方频道 · {backup} 备用号。', [
      brandField('brand_name', '品牌名（中文）', brand.name, '搜搜'),
      brandField('brand_latin', '英文名', brand.latin, 'SouSou'),
      brandField('brand_official_channel', '官方频道', brand.official_channel, '@channel'),
      brandField('brand_backup_bot', '备用机器人', brand.backup_bot, '@bot'),
      brandField('brand_menu_button', '左下角发现按钮（BotMenuButton）', brand.menu_button || '{英文}发现', '{英文}发现'),
    ]),
    formActions(h('button', { type: 'submit', class: 'btn btn-primary', text: '保存品牌配置' })));
  // 通知模板：默认文案在代码里，覆盖值存 app_settings.notify_templates；留空 = 恢复默认。
  const notifyTemplates = Array.isArray(notifyRes.templates) ? notifyRes.templates : [];
  const notifyFields = notifyTemplates.map((t) => h('label', { class: 'field' },
    h('span', { text: `${t.label}${t.overridden ? '（已自定义）' : ''}` }),
    h('textarea', {
      class: 'input', name: `notify_${t.key}`, rows: '3',
      'data-default': t.default,
      'aria-label': t.label,
    }, t.effective || t.default),
    h('small', { class: 'help', text: `${t.description} · 可用变量：${(t.vars || []).map((v) => `{${v}}`).join(' ')}（另可用 {品牌} {英文} {频道} {备用}）` }),
  ));
  const saveNotify = async (e, form) => {
    e.preventDefault();
    const templates = {};
    for (const t of notifyTemplates) {
      const el = form.elements.namedItem(`notify_${t.key}`);
      const val = String(el?.value || '').trim();
      // 与默认一致或留空 → 不写入覆盖值（恢复默认）。
      if (val && val !== String(t.default || '').trim()) templates[t.key] = val;
    }
    try {
      await api('/api/admin/notify-templates', { method: 'POST', body: { templates } });
      toast('通知模板已保存，Bot 下次推送即生效');
      await afterMutation();
    } catch (err) {
      toast(`保存失败：${errorMessage(err)}`);
    }
  };
  const notifyForm = h('form', { class: 'stack', onsubmit: (e) => saveNotify(e, notifyForm) },
    formCard('通知模板', '系统事件触发的主动推送统一走通知层（审核结果、封禁/解封、提现结果、子 Bot 停用、到期提醒）。这里改的是文案；留空或改回默认即恢复内置文案。变量用 {变量名} 占位。',
      notifyFields.length ? notifyFields : [h('p', { class: 'muted', text: '暂无通知模板。' })]),
    formActions(h('button', { type: 'submit', class: 'btn btn-primary', text: '保存通知模板' })));
  return {
    actions: [refreshButton()],
    body: h('div', { class: 'stack' },
      h('div', { class: 'tiles' },
        tile('服务状态', health.status === 'ok' ? '✅ 正常' : '⚠️ 异常', health.service || ''),
        tile('索引文档', fmtCompact(m.total_documents), `其中视频 ${fmtCompact(m.total_videos)}`),
        tile('收录频道 / 群组', fmtCompact(m.total_peers)),
        tile('待采集任务', fmtCompact(m.queued_crawl_tasks)),
        tile('今日搜索', fmtCompact(m.queries_today))),
      panel('品牌配置', brandForm, { hint: '保存后 Bot 下一条消息即按新品牌渲染；Telegram 个人资料与命令菜单在 Bot 重启后刷新。' }),
      panel('通知模板', notifyForm, { hint: '默认文案在代码中，修改后的覆盖值存 app_settings；保存后 Bot 下次推送即生效。' }),
      h('h2', { class: 'group-title', text: '后台任务' }),
      h('div', { class: 'tiles' }, JOBS.map(([key, label, staleMin]) => jobTile(label, (ov.jobs || {})[key], staleMin))),
      panel('配置边界', h('div', { class: 'stack' },
        h('p', { class: 'muted', text: '敏感配置由服务端环境变量管理，后台只读展示运行状态；收录规则与命中规则在「运维管理」内维护。' }),
        h('div', { class: 'row' },
          h('a', { class: 'btn', href: '#algorithm-weights', text: '收录规则' }),
          h('a', { class: 'btn', href: '#keywords', text: '命中规则' }),
          h('a', { class: 'btn', href: '#ranking', text: '排序调试' }))),
        { hint: '不在页面暴露 Token、支付密钥或数据库连接串。' }),
      panel('建议扩展', h('ul', { class: 'ranked' },
        ['API 密钥与 Webhook', '通知与告警', '备份与恢复', '数据字典 / 维度管理', '定时任务调度', '版本与发布记录'].map((x) => h('li', { text: x }))),
        { hint: '这些能力后续可继续收敛到系统管理，但仍应复用现有 app_settings / audit 架构。' })),
  };
}

async function renderPermissions() {
  const rows = [
    { role: '后台运营', auth: 'x-admin-token', scope: '全站', can: '审核、榜单/热搜编排、资金调整、系统配置' },
    { role: 'Miniapp 群主 / 频道主', auth: 'Telegram initData', scope: '自己绑定的群组/频道', can: '增长开关、安全策略、提交收录、查看经营数据' },
    { role: 'Bot 群管理员', auth: 'Telegram 管理员身份', scope: '当前群组/频道', can: '群设置、提交收录、举报与群管操作' },
    { role: '普通用户', auth: 'Telegram 用户', scope: '公开搜索与广告', can: '搜索、浏览、购买广告、举报' },
  ];
  return {
    actions: [refreshButton()],
    body: h('div', { class: 'stack' },
      dataTable({
        caption: '权限矩阵', rows,
        columns: [
          { label: '角色', render: (r) => h('b', { text: r.role }) },
          { label: '认证方式', render: (r) => h('span', { class: 'mono', text: r.auth }) },
          { label: '作用域', render: (r) => r.scope },
          { label: '可执行动作', render: (r) => r.can },
        ],
      }),
      panel('设计建议', h('p', { class: 'muted', text: '当前后台是单管理员口令模式；后续接入 can(user, action, resource) 后，可在本页配置角色、资源范围与审批策略，而不是在路由里硬编码角色。' }))),
  };
}

// 编排页唯一 schema：由 /api/admin/orchestration-schema 注入（Rust 能力目录 / 页面清单 / 榜单定义）。
const BOT_SCHEMA = {
  capabilities: [], builtin_pages: [], boards: [], actions: [],
  kinds: [], click_modes: [], special_kinds: [], brand: {}, bot_username: '',
  reply_keyboard: [], commands: [], input_field_placeholder: '🔍 输入关键词搜索...', menu_button_text: '',
  body_vars: { config: [], dynamic: [] }, body_templates: {},
};
const BOT_BRAND_VARS = [
  { token: '{品牌}', raw: '{brand}', cls: 'var-brand', label: '品牌名' },
  { token: '{英文}', raw: '{latin}', cls: 'var-latin', label: '英文名' },
  { token: '{频道}', raw: '{channel}', cls: 'var-channel', label: '官方频道' },
  { token: '{备用}', raw: '{backup}', cls: 'var-backup', label: '备用号' },
];
function botMenuLocalizeTokens(raw) {
  let out = String(raw == null ? '' : raw);
  for (const v of BOT_BRAND_VARS) out = out.split(v.raw).join(v.token);
  return out;
}
const BOT_VISIBILITY = [
  ['all', '全部'],
  ['private', '仅私聊'],
];

const botMenuDesigner = { path: [], selected: null, refText: '/start', menuButton: false };

function botMenuLabel(it) {
  if (!it) return '';
  const icon = String(it.icon || '').trim();
  const label = String(it.label || '').trim();
  return icon ? `${icon} ${label}` : label;
}

function botMenuFind(listKey, key) {
  return (BOT_SCHEMA[listKey] || []).find((it) => it.id === key || it.key === key || it.kind === key) || null;
}

function botMenuKindLabel(kind) {
  if (kind === 'url' || kind === 'webapp') return '打开链接';
  const hit = botMenuFind('kinds', kind);
  return hit ? hit.title : (kind || '未知');
}

function botMenuModeOf(node) {
  if (!node) return 'inline';
  if (node.kind === 'url' || node.kind === 'webapp') return 'url';
  return node.payload && node.payload.mode === 'new_message' ? 'new_message' : 'inline';
}

function parseBotMenuTitle(raw) {
  const text = String(raw || '').trim();
  if (!text) return { icon: '', label: '' };
  const emojiRe = /^[\p{Extended_Pictographic}\p{Emoji_Presentation}\uFE0F\u200D]+$/u;
  const spaceAt = text.search(/\s/);
  if (spaceAt > 0) {
    const head = text.slice(0, spaceAt);
    const rest = text.slice(spaceAt).trim();
    if (rest && emojiRe.test(head)) return { icon: head, label: rest };
  }
  const prefix = text.match(/^([\p{Extended_Pictographic}\p{Emoji_Presentation}\uFE0F\u200D]+)(.+)$/u);
  if (prefix && prefix[2]) return { icon: prefix[1], label: prefix[2].trim() };
  return { icon: '', label: text };
}

function botMenuPageSpec(page) {
  return (BOT_SCHEMA.builtin_pages || []).find((p) => p.key === page) || null;
}
function botMenuPageLabel(page) {
  const hit = botMenuPageSpec(page);
  return hit ? hit.title : (page || '—');
}
function botMenuBoardLabel(board) {
  const hit = botMenuFind('boards', board);
  return hit ? hit.title : (board || '—');
}
function botMenuActionLabel(action) {
  const hit = botMenuFind('actions', action);
  return hit ? hit.title : (action || '—');
}
function botMenuCapability(id) {
  return (BOT_SCHEMA.capabilities || []).find((c) => c.id === id) || null;
}
function botMenuExpandBrand(raw, brand) {
  const b = brand || BOT_SCHEMA.brand || brandState || {};
  return String(raw == null ? '' : raw)
    .split('{brand}').join(b.name || '')
    .split('{品牌}').join(b.name || '')
    .split('{latin}').join(b.latin || '')
    .split('{英文}').join(b.latin || '')
    .split('{channel}').join(b.official_channel || '')
    .split('{频道}').join(b.official_channel || '')
    .split('{backup}').join(b.backup_bot || '')
    .split('{备用}').join(b.backup_bot || '');
}

function botMenuPlainText(raw) {
  return String(raw || '')
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<[^>]+>/g, '');
}

/** 按 Telegram HTML 解析白名单把消息正文渲染成 DOM（加粗/斜体/等宽/链接），与 TG 实际显示一致。 */
function decodeTelegramEntities(text) {
  return String(text == null ? '' : text)
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;|&#x27;/g, "'")
    .replace(/&amp;/g, '&');
}

function renderTelegramHtml(container, raw) {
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

function botMenuApiBody(node, patch = {}) {
  return {
    id: Number(node.id || 0),
    parent_id: node.parent_id == null || node.parent_id === '' ? null : Number(node.parent_id),
    slot: Number(node.slot || 0),
    sort: Number(node.sort || 0),
    label: node.label || '',
    icon: node.icon || '',
    body_text: node.body_text || '',
    kind: node.kind || 'submenu',
    payload: node.payload && typeof node.payload === 'object' ? node.payload : {},
    visibility: node.visibility || 'all',
    enabled: node.enabled !== false,
    ...patch,
  };
}

function botMenuTargetSummary(node, childCount) {
  if (!node) return '';
  const p = node.payload && typeof node.payload === 'object' ? node.payload : {};
  switch (node.kind) {
    case 'builtin': return `内置页：${botMenuPageLabel(p.page)}`;
    case 'ranking_board': return `指定榜单：${botMenuBoardLabel(p.board)}`;
    case 'action': return `快捷动作：${botMenuActionLabel(p.action)}`;
    case 'capability': {
      const c = botMenuCapability(p.capability);
      const args = p.args ? ` · 参数 ${p.args}` : '';
      return `能力：${c ? c.title : (p.capability || '未选择')}${args}`;
    }
    case 'url':
    case 'webapp': return `${node.kind === 'webapp' ? 'WebApp' : '外链'}：${p.url || '—'}`;
    case 'submenu': return childCount ? `自定义子菜单 · ${childCount} 个子按钮` : '自定义子菜单 · 暂无子按钮';
    case 'hot_keywords': return '内置页：热搜榜';
    case 'category_list': return '内置页：发现更多';
    case 'ranking_index': return '内置页：排行榜总览';
    default: return botMenuKindLabel(node.kind);
  }
}

function botMenuDefaultPayload(kind) {
  switch (kind) {
    case 'builtin': return { page: (BOT_SCHEMA.builtin_pages[0] || {}).key || 'me_overview' };
    case 'ranking_board': return { board: (BOT_SCHEMA.boards[0] || {}).key || 'newcomer' };
    case 'action': return { action: (BOT_SCHEMA.actions[0] || {}).id || 'add_to_group' };
    case 'capability': return { capability: 'hot.window', args: '' };
    case 'url':
    case 'webapp': return { url: '' };
    default: return {};
  }
}

async function renderSubBots(params = new URLSearchParams()) {
  const channel = params.get('channel') || 'all';
  const beneficiary = params.get('beneficiary') || 'all';
  const status = params.get('status') || 'all';
  const q = params.get('q') || '';
  const qs = new URLSearchParams({ channel, beneficiary, status, q, tab: 'system' });
  const data = await api('/api/admin/bot-instances?' + qs.toString());
  const rows = Array.isArray(data.instances) ? data.instances : [];
  const channels = Array.isArray(data.channels) ? data.channels : [];
  const beneficiaries = Array.isArray(data.beneficiaries) ? data.beneficiaries : [];
  const keywords = Array.isArray(data.name_keywords) ? data.name_keywords.filter(Boolean) : [];
  const keywordHint = keywords.length ? keywords.map((k) => `「${k}」`).join(' 或 ') : '品牌关键词';
  const brandName = (data.brand && data.brand.name) || keywords[0] || '品牌';
  const defaultName = data.default_name || `${keywords[0] || ''}助手`;
  const activeDays = Number(data.active_user_window_days) || 7;
  const go = (patch) => {
    location.hash = hashFor('sub-bots', {
      channel, beneficiary, status, q: q || null, ...patch,
    });
  };

  const bindDialog = () => formDialog({
    title: '添加系统 BOT',
    description: `仅用于系统级多 BOT：后台手动填写 Token，由系统托管，受益人显示品牌名「${brandName}」。用户级克隆 BOT 请在系统 BOT 首页最后一行「克隆机器人」中创建。名称必须包含 ${keywordHint}，简介/描述由平台统一下发。`,
    fields: [
      { name: 'token', label: 'Bot Token', required: true, placeholder: '123456789:AA...', help: 'Token 会加密存储；环境变量中的主 BOT 不能再重复添加。' },
      { name: 'name', label: 'BOT 名称', required: true, value: defaultName, maxlength: 64, help: `必须包含 ${keywordHint}，最多 64 个字符。` },
    ],
    submitLabel: '添加',
    onSubmit: async (f) => {
      await api('/api/admin/bot-instances', {
        method: 'POST',
        body: { token: f.token, name: f.name },
      });
      toast('系统 BOT 已添加并同步资料');
    },
  });

  const addBtn = button('添加BOT', async () => {
    const done = await bindDialog();
    if (done !== null) await afterMutation();
  }, 'btn btn-sm btn-primary');

  const renameDialog = (inst) => formDialog({
    title: `修改名称 · @${inst.bot_username}`,
    description: `名称必须包含 ${keywordHint}；保存后会立即通过 Bot API 同步名称，同时保持平台的简介与描述。`,
    fields: [
      { name: 'name', label: 'BOT 名称', required: true, value: inst.bot_name || defaultName, maxlength: 64, help: `必须包含 ${keywordHint}，最多 64 个字符。` },
    ],
    submitLabel: '保存',
    onSubmit: async (f) => {
      await api(`/api/admin/bot-instances/${encodeURIComponent(inst.bot_username)}/name`, {
        method: 'POST', body: { name: f.name },
      });
      toast('名称已保存并同步');
    },
  });

  const syncBtn = (inst) => button('同步资料', async () => {
    await api(`/api/admin/bot-instances/${encodeURIComponent(inst.bot_username)}/sync-profile`, { method: 'POST' });
    toast('已重新对齐资料');
    await afterMutation();
  }, 'btn btn-sm');

  const deleteBtn = (inst) => button('删除', async () => {
    const ok = await formDialog({
      title: `删除 BOT @${inst.bot_username}？`,
      description: '会立即停止该 Bot 的 polling；Bot Token 与实例记录将从平台删除（不会删除 Telegram 上的 Bot）。',
      submitLabel: '删除', tone: 'danger',
      onSubmit: async () => true,
    });
    if (!ok) return;
    await api(`/api/admin/bot-instances/${encodeURIComponent(inst.bot_username)}`, { method: 'DELETE' });
    toast('BOT 已删除');
    await afterMutation();
  }, 'btn btn-sm btn-danger');

  const statusSwitch = (b) => {
    if (!b.can_edit) {
      return switchEl({
        checked: Boolean(b.is_active), disabled: true, label: '环境变量托管，不能在此启停',
      });
    }
    return switchEl({
      checked: Boolean(b.is_active), label: '启用 BOT',
      onChange: async (v) => {
        await api(`/api/admin/bot-instances/${encodeURIComponent(b.bot_username)}/active`, {
          method: 'POST', body: { active: v },
        });
        toast(v ? 'BOT 已启用' : 'BOT 已停用');
        await afterMutation();
      },
    });
  };

  const beneficiaryCell = (b) => {
    if (b.owner_tg_uid) {
      return h('div', { class: 'cell-main' },
        h('b', { text: `用户 ${b.owner_tg_uid}` }),
        h('span', { class: 'sub mono', text: String(b.owner_tg_uid) }));
    }
    return h('b', { text: b.beneficiary || brandName });
  };

  const table = dataTable({
    caption: 'BOT列表',
    rows,
    empty: (q || channel !== 'all' || beneficiary !== 'all' || status !== 'all')
      ? '没有符合筛选条件的 BOT。'
      : '还没有 BOT。系统级多 BOT 可通过「添加BOT」接入；用户级克隆 BOT 由系统 BOT 首页最后一行「克隆机器人」创建。',
    columns: [
      {
        label: 'BOT',
        render: (b) => h('div', { class: 'cell-main' },
          h('b', { text: b.bot_name || `@${b.bot_username}` }),
          h('span', { class: 'sub' },
            extLink(`https://t.me/${b.bot_username}`, `@${b.bot_username}`),
            b.bot_id ? ` · ${b.bot_id}` : '',
            b.token_masked ? ` · ${b.token_masked}` : '')),
      },
      { label: '受益人', render: beneficiaryCell },
      { label: '状态', render: (b) => h('div', { class: 'cell-main' }, statusSwitch(b)) },
      {
        label: '资料',
        render: (b) => h('div', { class: 'cell-main' },
          badge({ aligned: ['已对齐', 'good'], drift: ['未对齐', 'bad'] }, b.profile_aligned ? 'aligned' : 'drift'),
          h('span', { class: 'sub wrap-anywhere', text: b.profile_aligned
            ? (b.revenue_enabled ? '收益能力正常' : '收益能力恢复中')
            : `${(b.profile_drift || []).join(' / ') || '待同步'} · 收益已暂停` })),
      },
      {
        label: '活跃用户',
        num: true,
        render: (b) => h('span', {
          title: `近 ${activeDays} 天在该 BOT 渠道有搜索任务的去重用户数`,
          text: fmtNum(b.active_users || 0),
        }),
      },
      { label: '最后活跃', render: (b) => (b.last_active_at ? h('span', { title: '最后一次处理更新或产生搜索任务的时间' }, time(b.last_active_at)) : h('span', { class: 'muted', text: '—' })) },
      {
        label: '操作',
        render: (b) => {
          if (!b.can_edit) return h('span', { class: 'muted', text: '环境变量托管' });
          return h('div', { class: 'row wrap' },
            button('改名', async () => {
              const done = await renameDialog(b);
              if (done !== null) await afterMutation();
            }, 'btn btn-sm'),
            syncBtn(b),
            deleteBtn(b));
        },
      },
    ],
  });

  const searchInput = h('input', {
    type: 'search', value: q, placeholder: 'BOT 名称 / @用户名 / ID / 受益人',
    'aria-label': '搜索 BOT',
  });
  searchInput.addEventListener('keydown', (e) => { if (e.key === 'Enter') go({ q: searchInput.value.trim() }); });
  const channelOptions = [['all', '全部渠道']].concat(
    channels.map((ch) => {
      const clean = String(ch).replace(/^@/, '');
      return [clean.toLowerCase(), `@${clean}`];
    }));
  const beneficiaryOptions = [['all', '全部受益人']].concat(
    beneficiaries.map(([value, label]) => [String(value), String(label)]));
  const statusOptions = [['all', '全部状态'], ['active', '启用'], ['inactive', '停用']];

  const toolbar = h('div', { class: 'toolbar' },
    filterSelect('channel', channel, channelOptions, '渠道', (v) => go({ channel: v })),
    filterSelect('beneficiary', beneficiary, beneficiaryOptions, '受益人', (v) => go({ beneficiary: v })),
    filterSelect('status', status, statusOptions, '状态', (v) => go({ status: v })),
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), searchInput),
    button('搜索', () => go({ q: searchInput.value.trim() }), 'btn btn-sm btn-primary'),
    addBtn,
    refreshButton());

  const body = h('div', {});
  if (data.token_encryption_configured === false) {
    body.append(h('div', { class: 'callout' }, '尚未配置 BOT_TOKEN_ENC_KEY：BOT Token 无法加密，添加会被拒绝。请在服务端环境变量中设置后重启。'));
  }
  body.append(toolbar, table);
  return { body, actions: [] };
}

async function renderDiscoveryMetrics(params = new URLSearchParams()) {
  const days = Number(params.get('days')) === 30 ? 30 : 7;
  const data = await api(`/api/admin/discovery/metrics?days=${days}`);
  const top = Array.isArray(data.top_not_interested) ? data.top_not_interested : [];
  const go = (patch) => {
    location.hash = hashFor('discovery-metrics', { days, ...patch });
  };
  const kpis = kpiRow([
    { label: `曝光（近 ${days} 天）`, value: fmtNum(data.impressions || 0), hint: '发现页推荐与分类页曝光（统一 traffic_events）' },
    { label: '点击', value: fmtNum(data.clicks || 0), hint: '推荐深链点击 / 打开内容 / 点赞' },
    { label: '不感兴趣', value: fmtNum(data.not_interested || 0), hint: '反馈闭环：已从该用户发现页过滤' },
  ]);
  const table = dataTable({
    caption: '不感兴趣 · 主体 Top 10',
    rows: top.map(([peerId, count]) => ({ peer_id: peerId, count })),
    empty: `近 ${days} 天还没有「不感兴趣」反馈。`,
    columns: [
      { label: '主体', render: (r) => h('span', { class: 'mono', text: String(r.peer_id) }) },
      { label: '不感兴趣次数', num: true, render: (r) => fmtNum(r.count) },
    ],
  });
  const toolbar = h('div', { class: 'toolbar' },
    segmented([['7', '近 7 天'], ['30', '近 30 天']], String(days), (v) => go({ days: Number(v) }), '统计窗口'),
    refreshButton());
  return { body: h('div', {}, toolbar, kpis, table), actions: [] };
}

async function renderClonedBots(params = new URLSearchParams()) {
  const source = params.get('source') || 'all';
  const status = params.get('status') || 'all';
  const q = params.get('q') || '';
  const qs = new URLSearchParams({ source, status, q });
  const data = await api('/api/admin/cloned-bots?' + qs.toString());
  const rows = Array.isArray(data.instances) ? data.instances : [];
  const activeDays = Number(data.active_user_window_days) || 7;
  const go = (patch) => {
    location.hash = hashFor('cloned-bots', { source, status, q: q || null, ...patch });
  };

  const sourceCell = (b) => {
    const p = b.source_profile || {};
    const uid = b.source_uid || b.owner_tg_uid || 0;
    const nickname = (p.nickname || '').trim();
    const username = (p.username || '').trim();
    const top = nickname || (username ? `@${username}` : `用户 ${uid}`);
    const bottom = username ? `@${username}` : String(uid);
    return h('div', { class: 'cell-main' },
      h('b', { text: top, title: `UID ${uid}` }),
      h('span', { class: 'sub' },
        username ? extLink(`https://t.me/${username}`, bottom) : bottom,
        h('span', { class: 'muted', text: ` · UID ${uid}` })));
  };

  const featureChips = (b) => {
    const chips = [];
    chips.push(b.is_active ? h('span', { class: 'chip good', text: '启用' }) : h('span', { class: 'chip bad', text: '停用' }));
    chips.push(b.profile_aligned ? h('span', { class: 'chip good', text: '资料对齐' }) : h('span', { class: 'chip bad', text: `资料漂移${(b.profile_drift || []).length ? '：' + b.profile_drift.join('/') : ''}` }));
    chips.push(b.revenue_enabled ? h('span', { class: 'chip good', text: '收益正常' }) : h('span', { class: 'chip warn', text: '收益暂停' }));
    chips.push(h('span', { class: 'chip', text: b.profile_mode || 'full_access' }));
    return h('div', { class: 'row wrap' }, ...chips);
  };

  const growthBtn = (b) => button('每日增长', async () => {
    const g = await api(`/api/admin/bot-instances/${encodeURIComponent(b.bot_username)}/growth?days=7`);
    const daily = Array.isArray(g.daily) ? g.daily : [];
    const rowsHtml = daily.map((d) => h('tr', {},
      h('td', { text: d.day }),
      h('td', { class: 'num', text: fmtNum(d.active_users || 0) }),
      h('td', { class: 'num', text: fmtNum(d.search_tasks || 0) }),
      h('td', { class: 'num', text: fmtNum(d.impressions || 0) }),
      h('td', { class: 'num', text: fmtNum(d.clicks || 0) })));
    const table = h('table', { class: 'table' },
      h('thead', {}, h('tr', {},
        h('th', { text: '日期' }), h('th', { text: '活跃用户' }), h('th', { text: '搜索任务' }),
        h('th', { text: '曝光' }), h('th', { text: '点击' }))),
      h('tbody', {}, ...rowsHtml));
    openDrawer(`@${b.bot_username} · 每日增长`, h('div', {},
      drawerSection('近 7 天（按渠道归因）', table),
      drawerSection('当前状态', h('div', { class: 'row wrap' }, featureChips(b)))));
  }, 'btn btn-sm');

  const toggleBtn = (b) => button(b.is_active ? '停用' : '启用', async () => {
    await api(`/api/admin/bot-instances/${encodeURIComponent(b.bot_username)}/active`, {
      method: 'POST', body: { active: !b.is_active },
    });
    toast(b.is_active ? '已停用' : '已启用');
    await afterMutation();
  }, 'btn btn-sm');

  const table = dataTable({
    caption: '克隆BOT',
    rows,
    empty: (q || source !== 'all' || status !== 'all')
      ? '没有符合筛选条件的克隆 BOT。'
      : '还没有用户克隆 BOT。用户在系统 BOT 首页最后一行「克隆机器人」创建。',
    columns: [
      { label: '来源', render: sourceCell },
      {
        label: '渠道',
        render: (b) => h('div', { class: 'cell-main' },
          h('b', { text: b.bot_name || `@${b.bot_username}` }),
          h('span', { class: 'sub' }, extLink(`https://t.me/${b.bot_username}`, `@${b.bot_username}`))),
      },
      { label: '类型', render: (b) => h('span', { class: 'chip', text: '克隆 BOT' }) },
      {
        label: '人数',
        num: true,
        render: (b) => h('span', {
          title: `近 ${activeDays} 天在该渠道有搜索任务的去重用户数`,
          text: fmtNum(b.active_users || 0),
        }),
      },
      { label: '功能状态', render: featureChips },
      { label: '操作', render: (b) => h('div', { class: 'row wrap' }, growthBtn(b), toggleBtn(b)) },
    ],
  });

  const searchInput = h('input', {
    type: 'search', value: q, placeholder: 'BOT 名称 / @用户名 / ID / 来源 UID',
    'aria-label': '搜索克隆 BOT',
  });
  searchInput.addEventListener('keydown', (e) => { if (e.key === 'Enter') go({ q: searchInput.value.trim() }); });
  const statusOptions = [['all', '全部状态'], ['active', '启用'], ['inactive', '停用']];
  const toolbar = h('div', { class: 'toolbar' },
    filterSelect('status', status, statusOptions, '状态', (v) => go({ status: v })),
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), searchInput),
    button('搜索', () => go({ q: searchInput.value.trim() }), 'btn btn-sm btn-primary'),
    refreshButton());
  const body = h('div', {});
  if (source !== 'all') {
    body.append(h('div', { class: 'callout' }, `当前按来源 UID ${source} 过滤。`, ' ', h('a', { href: hashFor('cloned-bots', {}), text: '查看全部' })));
  }
  body.append(toolbar, table);
  return { body, actions: [] };
}

async function renderBots() {
  const [menuData, rootData, publicMenu, schemaData] = await Promise.all([
    api('/api/admin/menu-items'),
    api('/api/admin/menu-root').catch(() => ({ text: '' })),
    api('/api/menu').catch(() => ({ bot_username: null })),
    api('/api/admin/orchestration-schema').catch(() => ({})),
  ]);
  BOT_SCHEMA.capabilities = Array.isArray(schemaData.capabilities) ? schemaData.capabilities : [];
  BOT_SCHEMA.builtin_pages = Array.isArray(schemaData.builtin_pages) ? schemaData.builtin_pages : [];
  BOT_SCHEMA.boards = Array.isArray(schemaData.boards) ? schemaData.boards : [];
  BOT_SCHEMA.actions = Array.isArray(schemaData.actions) ? schemaData.actions : [];
  BOT_SCHEMA.kinds = Array.isArray(schemaData.kinds) ? schemaData.kinds : [];
  BOT_SCHEMA.click_modes = Array.isArray(schemaData.click_modes) ? schemaData.click_modes : [];
  BOT_SCHEMA.special_kinds = Array.isArray(schemaData.special_kinds) ? schemaData.special_kinds : [];
  BOT_SCHEMA.brand = schemaData.brand || { ...brandState };
  BOT_SCHEMA.bot_username = schemaData.bot_username || '';
  BOT_SCHEMA.reply_keyboard = Array.isArray(schemaData.reply_keyboard) ? schemaData.reply_keyboard : [];
  BOT_SCHEMA.commands = Array.isArray(schemaData.commands) ? schemaData.commands : [];
  BOT_SCHEMA.input_field_placeholder = schemaData.input_field_placeholder || '输入关键词搜索...';
  BOT_SCHEMA.body_vars = schemaData.body_vars || { config: [], dynamic: [] };
  BOT_SCHEMA.body_templates = schemaData.body_templates || {};

  const botUsername = (publicMenu && publicMenu.bot_username ? String(publicMenu.bot_username).replace(/^@/, '') : '')
    || String(BOT_SCHEMA.bot_username || '').replace(/^@/, '') || 'sousou_bot';
  // rootText 只保存后台配置的原始模板（含 {brand} 等占位），渲染后的欢迎语来自 previewRoot.text。
  let rootText = rootData && typeof rootData.text === 'string' ? rootData.text : '';
  let rootHintText = rootData && typeof rootData.hint === 'string' ? rootData.hint : '';
  let rootSaveTimer = null;
  let all = Array.isArray(menuData.menu_items) ? menuData.menu_items.map((n) => ({ ...n })) : [];
  let previewRoot = null;
  let previewPage = null;
  let previewFor = '__none__';
  let previewSeq = 0;
  let simPreview = null; // 实时预览栈顶：{ kind, label, input, capability, args, page }（真实后端渲染，只读、无副作用）
  let simBackStack = [];
  let keyboardOpen = true;
  try { keyboardOpen = localStorage.getItem('sousou.bot.keyboard_open') !== '0'; } catch (_) { /* ignore */ }
  let composerDraft = '';
  let profileOpen = false;
  let profileData = null;
  let profileForm = { name: '', short_description: '', description: '' };
  let profileTouched = false;
  let profileSaveTimer = null;
  let profileSeq = 0;
  const PREVIEW_UID = 88888888;
  const PREVIEW_NAME = '用户88888888';
  let menuButtonTemplate = null;
  let menuButtonSaveTimer = null;
  let cmdPopupIndex = 0;
  let cmdDismissed = false;
  let byId = new Map();
  const rebuildIndex = () => { byId = new Map(all.map((n) => [Number(n.id), n])); };
  rebuildIndex();

  const sortNodes = (arr) => arr.slice().sort((a, b) => (Number(a.slot) - Number(b.slot)) || (Number(a.sort) - Number(b.sort)) || (Number(a.id) - Number(b.id)));
  const parentIdOf = (node) => (node && node.parent_id != null && node.parent_id !== '' ? Number(node.parent_id) : null);
  const childrenOf = (parentId) => sortNodes(all.filter((n) => parentIdOf(n) === parentId));
  const ancestorsOf = (node) => {
    const out = [];
    let cur = node;
    let guard = 0;
    while (cur && guard < 64) {
      out.unshift(cur);
      cur = parentIdOf(cur) != null ? byId.get(parentIdOf(cur)) : null;
      guard += 1;
    }
    return out;
  };
  const isContainer = (node) => Boolean(node) && (node.kind === 'submenu' || node.kind === 'builtin' || childrenOf(Number(node.id)).length > 0);
  const nodeHasPage = (node) => Boolean(node) && ['submenu', 'builtin', 'hot_keywords', 'category_list', 'ranking_index', 'ranking_board', 'capability', 'page'].includes(node.kind);

  const resolveView = () => {
    const validPath = [];
    let expected = null;
    for (const raw of botMenuDesigner.path || []) {
      const id = Number(raw);
      const node = byId.get(id);
      if (!node || parentIdOf(node) !== expected) break;
      validPath.push(id);
      expected = id;
    }
    botMenuDesigner.path = validPath;
    const currentParentId = validPath.length ? validPath[validPath.length - 1] : null;
    const currentPage = currentParentId == null ? null : byId.get(currentParentId) || null;
    const pageButtons = childrenOf(currentParentId);
    let selectedId = botMenuDesigner.selected == null ? null : Number(botMenuDesigner.selected);
    const selectable = (id) => id === currentParentId || pageButtons.some((n) => Number(n.id) === id);
    if (selectedId == null || !byId.has(selectedId) || !selectable(selectedId)) {
      // 根层默认不选中任何按钮（右侧显示根欢迎语与页面级工具）；子层默认选中当前页面节点。
      selectedId = currentParentId != null ? currentParentId : null;
    }
    botMenuDesigner.selected = selectedId;
    const selected = selectedId == null ? null : byId.get(selectedId) || null;
    return { validPath, currentParentId, currentPage, pageButtons, selectedId, selected };
  };

  const phoneMount = h('div', { class: 'phone-mount' });
  const inspectorMount = h('aside', { class: 'bot-inspector' });

  let saveState = { text: '自动保存已开启', tone: '' };
  let saveStatusEl = null;
  let saveSeq = 0;
  const timers = new Map();
  const setSaveStatus = (text, tone = '') => {
    saveState = { text, tone };
    if (saveStatusEl && saveStatusEl.isConnected) {
      saveStatusEl.textContent = text;
      saveStatusEl.className = `menu-autosave ${tone}`.trim();
    }
  };
  const replaceLocal = (item) => {
    if (!item) return;
    const existing = all.find((n) => Number(n.id) === Number(item.id));
    if (existing) Object.assign(existing, item);
    else all.push({ ...item });
    rebuildIndex();
  };
  const persistNode = async (id) => {
    const node = byId.get(Number(id));
    if (!node) return;
    const seq = ++saveSeq;
    setSaveStatus('保存中…', 'saving');
    try {
      const res = await api('/api/admin/menu-items', { method: 'POST', body: botMenuApiBody(node) });
      if (res && res.menu_item) replaceLocal(res.menu_item);
      if (seq === saveSeq) setSaveStatus('已自动保存', 'saved');
      paintCrumbs();
      loadPreview();
    } catch (err) {
      if (seq === saveSeq) setSaveStatus('保存失败', 'error');
      toast(`自动保存失败：${errorMessage(err)}`, 'error');
    }
  };
  const scheduleSave = (id, delay = 450) => {
    const key = Number(id);
    if (timers.has(key)) clearTimeout(timers.get(key));
    setSaveStatus('待保存…', 'pending');
    timers.set(key, setTimeout(() => {
      timers.delete(key);
      persistNode(key);
    }, delay));
  };
  const flushSave = (id) => {
    const key = Number(id);
    if (timers.has(key)) { clearTimeout(timers.get(key)); timers.delete(key); }
    persistNode(key);
  };
  const dropSaveTimer = (id) => {
    const key = Number(id);
    if (timers.has(key)) { clearTimeout(timers.get(key)); timers.delete(key); }
  };

  const createNode = async (body) => {
    const payload = botMenuApiBody({
      id: 0,
      parent_id: null,
      slot: 0,
      sort: 10,
      label: '新按钮',
      icon: '🔹',
      body_text: '',
      kind: 'submenu',
      payload: {},
      visibility: 'all',
      enabled: true,
    }, body);
    const res = await api('/api/admin/menu-items', { method: 'POST', body: payload });
    if (!res || !res.menu_item) throw new Error('创建菜单节点失败');
    all.push({ ...res.menu_item });
    rebuildIndex();
    return res.menu_item;
  };
  const updateNode = async (node, patch) => {
    const res = await api('/api/admin/menu-items', { method: 'POST', body: botMenuApiBody(node, patch) });
    if (res && res.menu_item) replaceLocal(res.menu_item);
    return res && res.menu_item ? res.menu_item : null;
  };

  const persistRowLayout = async (rowsData) => {
    for (let r = 0; r < rowsData.length; r += 1) {
      const row = rowsData[r];
      for (let c = 0; c < row.length; c += 1) {
        const node = row[c];
        const slot = r;
        const sort = (c + 1) * 10;
        if (Number(node.slot) !== slot || Number(node.sort) !== sort) {
          await updateNode(node, { slot, sort });
        }
      }
    }
  };

  const selectNode = (id) => {
    simPreview = null;
    simBackStack = [];
    botMenuDesigner.menuButton = false;
    botMenuDesigner.selected = Number(id);
    paintPhone();
    paintInspector();
  };
  const openNode = (node) => {
    if (!node) return;
    simPreview = null;
    simBackStack = [];
    if (botMenuModeOf(node) === 'new_message') botMenuDesigner.refText = botMenuLabel(node) || '/start';
    botMenuDesigner.menuButton = false;
    botMenuDesigner.path = ancestorsOf(node).map((n) => Number(n.id));
    botMenuDesigner.selected = Number(node.id);
    paintAll();
  };
  const goUp = () => {
    simPreview = null;
    simBackStack = [];
    const view = resolveView();
    if (!view.validPath.length) return;
    const nextPath = view.validPath.slice(0, -1);
    botMenuDesigner.menuButton = false;
    botMenuDesigner.path = nextPath;
    botMenuDesigner.selected = nextPath.length ? nextPath[nextPath.length - 1] : null;
    paintAll();
  };

  const addChildToNode = async (parentId) => {
    let parent = byId.get(Number(parentId));
    if (!parent) return;
    try {
      if (parent.kind !== 'submenu' && parent.kind !== 'builtin') {
        await updateNode(parent, { kind: 'submenu', payload: {} });
        parent = byId.get(Number(parentId));
        toast('已将该按钮切换为自定义子菜单');
      }
      const kids = childrenOf(Number(parentId));
      const slot = kids.length ? Math.max(...kids.map((n) => Number(n.slot))) + 1 : 0;
      const created = await createNode({
        parent_id: Number(parentId),
        slot,
        sort: 10,
        label: '新按钮',
        icon: '🔹',
        kind: 'submenu',
        body_text: '',
      });
      botMenuDesigner.path = ancestorsOf(byId.get(Number(parentId))).map((n) => Number(n.id));
      botMenuDesigner.selected = Number(created.id);
      toast('已创建内部按钮，在右侧编辑文案');
      paintAll();
    } catch (err) {
      toast(`创建失败：${errorMessage(err)}`, 'error');
    }
  };

  const addSibling = async (mode = 'below') => {
    const view = resolveView();
    const sel = view.selected;
    try {
      if (!sel) {
        const siblings = childrenOf(view.currentParentId);
        const slot = siblings.length ? Math.max(...siblings.map((n) => Number(n.slot))) + 1 : 0;
        const created = await createNode({ parent_id: view.currentParentId, slot, sort: 10 });
        botMenuDesigner.selected = Number(created.id);
        toast('已创建按钮，在右侧编辑');
        paintAll();
        return;
      }
      const parentId = parentIdOf(sel);
      const siblings = childrenOf(parentId);
      if (mode === 'right') {
        const rowItems = siblings
          .filter((n) => Number(n.slot) === Number(sel.slot))
          .sort((a, b) => (Number(a.sort) - Number(b.sort)) || (Number(a.id) - Number(b.id)));
        if (rowItems.length >= 5) {
          toast('该行已有 5 个按钮，已在下方新建整行');
          const slot = Math.max(...siblings.map((n) => Number(n.slot))) + 1;
          const created = await createNode({ parent_id: parentId, slot, sort: 10 });
          botMenuDesigner.selected = Number(created.id);
          paintAll();
          return;
        }
        const created = await createNode({ parent_id: parentId, slot: Number(sel.slot), sort: 9999 });
        const row = childrenOf(parentId)
          .filter((n) => Number(n.slot) === Number(sel.slot))
          .sort((a, b) => (Number(a.sort) - Number(b.sort)) || (Number(a.id) - Number(b.id)));
        const ids = row.map((n) => Number(n.id)).filter((id) => id !== Number(created.id));
        const selIdx = ids.indexOf(Number(sel.id));
        ids.splice(selIdx + 1, 0, Number(created.id));
        for (let i = 0; i < ids.length; i += 1) {
          const node = byId.get(ids[i]);
          if (!node) continue;
          const sort = (i + 1) * 10;
          if (Number(node.sort) !== sort) await updateNode(node, { slot: Number(sel.slot), sort });
        }
        botMenuDesigner.selected = Number(created.id);
        toast('已在同一行添加按钮，宽度自动适应');
        paintAll();
        return;
      }
      const selRow = Number(sel.slot);
      const newSlot = selRow + 1;
      const toShift = siblings
        .filter((n) => Number(n.slot) >= newSlot)
        .sort((a, b) => Number(b.slot) - Number(a.slot));
      for (const node of toShift) await updateNode(node, { slot: Number(node.slot) + 1 });
      const created = await createNode({ parent_id: parentId, slot: newSlot, sort: 10 });
      botMenuDesigner.selected = Number(created.id);
      toast('已在下方创建整行按钮，在右侧编辑');
      paintAll();
    } catch (err) {
      toast(`创建失败：${errorMessage(err)}`, 'error');
    }
  };

  const moveSelected = async (dir) => {
    const view = resolveView();
    const sel = view.selected;
    if (!sel) return;
    const siblings = childrenOf(parentIdOf(sel));
    const ids = siblings.map((n) => Number(n.id));
    const idx = ids.indexOf(Number(sel.id));
    const swap = idx + dir;
    if (idx < 0 || swap < 0 || swap >= ids.length) return;
    const other = siblings[swap];
    try {
      await updateNode(sel, { slot: Number(other.slot), sort: Number(other.sort) });
      await updateNode(other, { slot: Number(sel.slot), sort: Number(sel.sort) });
      toast('位置已调整');
      paintAll();
    } catch (err) {
      toast(`调整失败：${errorMessage(err)}`, 'error');
    }
  };

  const deleteSelectedNow = async (alreadyDeleted = false) => {
    const view = resolveView();
    const sel = view.selected;
    if (!sel) return;
    if (!alreadyDeleted) {
      try {
        await api(`/api/admin/menu-items/${sel.id}`, { method: 'DELETE' });
      } catch (err) {
        toast(`删除失败：${errorMessage(err)}`, 'error');
        return;
      }
    }
    dropSaveTimer(sel.id);
    const removedIds = new Set([Number(sel.id)]);
    let grew = true;
    while (grew) {
      grew = false;
      for (const n of all) {
        if (!removedIds.has(Number(n.id)) && n.parent_id != null && removedIds.has(Number(n.parent_id))) {
          removedIds.add(Number(n.id));
          grew = true;
        }
      }
    }
    all = all.filter((n) => !removedIds.has(Number(n.id)));
    rebuildIndex();
    botMenuDesigner.path = (botMenuDesigner.path || []).filter((id) => !removedIds.has(Number(id)));
    botMenuDesigner.selected = null;
    toast(`已删除「${sel.label}」`);
    paintAll();
  };

  const paintCrumbs = () => {};

  const previewParams = (extra = {}) => {
    const params = new URLSearchParams();
    params.set('uid', String(PREVIEW_UID));
    params.set('name', PREVIEW_NAME);
    for (const [k, v] of Object.entries(extra || {})) {
      if (v == null || v === '') continue;
      params.set(k, String(v));
    }
    const qs = params.toString();
    return qs ? `?${qs}` : '';
  };

  const loadPreview = async () => {
    const view = resolveView();
    const key = view.currentPage ? Number(view.currentPage.id) : 'root';
    const seq = ++previewSeq;
    try {
      const data = await api(key === 'root'
        ? `/api/admin/menu-preview${previewParams()}`
        : `/api/admin/menu-preview${previewParams({ node_id: key })}`);
      if (seq !== previewSeq) return;
      if (key === 'root') previewRoot = data;
      else previewPage = data;
      previewFor = key;
    } catch (err) {
      if (seq !== previewSeq) return;
      previewFor = key;
      if (key === 'root') previewRoot = null;
      else previewPage = null;
    }
    if (!simPreview) paintPhone();
  };

  const loadBotProfile = async () => {
    const seq = ++profileSeq;
    try {
      const data = await api('/api/admin/bot-profile');
      if (seq !== profileSeq) return;
      profileData = data;
      if (!profileTouched) profileForm = { ...(data.profile || {}) };
      paintPhone();
      paintInspector();
    } catch (err) {
      toast(`加载 Bot 资料失败：${errorMessage(err)}`, 'error');
    }
  };
  const closeBotProfile = () => {
    profileOpen = false;
    paintPhone();
    paintInspector();
  };
  const openBotProfile = () => {
    if (simPreview) { goRoot(); return; }
    profileOpen = true;
    profileTouched = false;
    if (!profileData) profileForm = { name: '', short_description: '', description: '' };
    paintPhone();
    paintInspector();
    if (!profileData) loadBotProfile();
  };
  const profileFieldValue = (key) => {
    const raw = String((profileForm && profileForm[key]) || '').trim();
    const fallback = String((profileData && profileData.defaults && profileData.defaults[key]) || '');
    return botMenuExpandBrand(raw || fallback, BOT_SCHEMA.brand || brandState);
  };
  // 与其他编排面板一致：输入防抖自动保存并推送（不再单独造一套“保存”按钮交互）。
  const scheduleBotProfileSave = () => {
    profileTouched = true;
    setSaveStatus('待保存…', 'pending');
    if (profileSaveTimer) clearTimeout(profileSaveTimer);
    profileSaveTimer = setTimeout(async () => {
      profileSaveTimer = null;
      setSaveStatus('保存中…', 'saving');
      try {
        const res = await api('/api/admin/bot-profile', {
          method: 'POST',
          body: {
            name: profileForm.name,
            short_description: profileForm.short_description,
            description: profileForm.description,
          },
        });
        if (profileData) {
          profileData.profile = res.profile;
          profileData.resolved = res.resolved;
        }
        profileTouched = false;
        const errs = Array.isArray(res.errors) ? res.errors : [];
        if (errs.length && !res.synced) {
          setSaveStatus('已保存，推送失败', 'error');
        } else {
          setSaveStatus(res.synced > 0 ? '已保存并同步' : '已自动保存', 'saved');
        }
      } catch (err) {
        setSaveStatus('保存失败', 'error');
        toast(`保存失败：${errorMessage(err)}`, 'error');
      }
    }, 700);
  };
  const paintProfilePhone = (screen, brandLetter) => {
    const username = (profileData && profileData.username) || botUsername;
    const displayName = profileFieldValue('name') || `@${username}`;
    const shortDesc = profileFieldValue('short_description');
    const desc = profileFieldValue('description');
    screen.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      showContextMenu(e.clientX, e.clientY, [
        { label: '↩ 返回聊天', run: closeBotProfile },
        { label: '✏️ 编辑 Bot 名称', run: () => { const inp = inspectorMount.querySelector('[aria-label="Bot 名称"]'); if (inp) { inp.focus(); inp.select(); } } },
      ]);
    });
    screen.append(
      h('div', { class: 'phone-chat-head phone-profile-head' },
        h('button', {
          type: 'button', class: 'phone-back', text: '‹', title: '返回聊天', 'aria-label': '返回聊天',
          onclick: closeBotProfile,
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
  };

  const pushSimPreview = (entry) => {
    if (simPreview) simBackStack.push(simPreview);
    simPreview = entry;
    paintPhone();
  };

  const openCapabilityPreview = async (capability, args = '', label = '') => {
    if (!capability) return;
    try {
      let page;
      if (capability === 'nav.start') {
        page = await api(`/api/admin/menu-preview${previewParams()}`);
      } else {
        page = await api(`/api/admin/menu-preview${previewParams({ capability, args })}`);
      }
      const cap = botMenuCapability(capability);
      pushSimPreview({
        kind: 'capability',
        capability,
        args: args || '',
        label: label || (cap ? cap.title : capability),
        page,
      });
    } catch (err) {
      toast(`该能力暂无独立页面预览（${errorMessage(err)}）`, 'error');
    }
  };

  /** 编排预览：按真实 s: 回调状态重渲染搜索结果页（与线上 Bot 同源）。 */
  const openSearchCallbackPreview = async (callback) => {
    const keyword = simPreview && simPreview.kind === 'message' ? simPreview.input : '';
    if (!keyword) return;
    try {
      const res = await api('/api/admin/bot-simulate', {
        method: 'POST',
        body: { text: keyword, callback, uid: PREVIEW_UID, name: PREVIEW_NAME },
      });
      if (!res || !res.page) throw new Error('empty response');
      simPreview = { kind: 'message', input: keyword, label: simPreview ? simPreview.label : keyword, page: res.page };
      paintPhone();
    } catch (err) {
      toast(`搜索分页预览失败：${errorMessage(err)}`, 'error');
    }
  };

  const sendSimulatorInput = async (text) => {
    const raw = String(text == null ? '' : text).trim();
    if (!raw) return;
    composerDraft = '';
    try {
      const res = await api('/api/admin/bot-simulate', {
        method: 'POST',
        body: { text: raw, uid: PREVIEW_UID, name: PREVIEW_NAME },
      });
      if (!res || !res.page) throw new Error('empty response');
      simBackStack = [];
      simPreview = { kind: 'message', input: raw, label: raw, page: res.page };
      paintPhone();
    } catch (err) {
      toast(`发送失败：${errorMessage(err)}`, 'error');
    }
  };

  const closeSimPreview = () => {
    if (!simPreview) return;
    simPreview = simBackStack.pop() || null;
    paintPhone();
  };

  const exitSimulation = () => {
    simPreview = null;
    simBackStack = [];
    paintPhone();
  };

  /** 编排态按钮：单击 = 执行点击 + 右侧显示该按钮内容（不再需要双击展开）。 */
  const executeDesignerNodeClick = (node) => {
    if (!node) return;
    simPreview = null;
    simBackStack = [];
    if (node.kind === 'capability') {
      selectNode(Number(node.id));
      const cap = node.payload && node.payload.capability;
      const args = (node.payload && node.payload.args) || '';
      if (cap) openCapabilityPreview(cap, args, botMenuLabel(node));
      return;
    }
    if (isContainer(node) || nodeHasPage(node)) {
      openNode(node);
      return;
    }
    selectNode(Number(node.id));
    if (node.kind === 'url' || node.kind === 'webapp') {
      const u = safeUrl((node.payload && node.payload.url) || '');
      if (u) window.open(u, '_blank', 'noopener,noreferrer');
      return;
    }
    toast(`按钮：${botMenuLabel(node)}`);
  };

  const goRoot = () => {
    simPreview = null;
    simBackStack = [];
    botMenuDesigner.menuButton = false;
    botMenuDesigner.path = [];
    botMenuDesigner.selected = null;
    botMenuDesigner.refText = '/start';
    paintAll();
  };

  const scheduleRootSave = (text = rootText, hint = rootHintText) => {
    if (typeof text === 'string') rootText = text;
    if (typeof hint === 'string') rootHintText = hint;
    setSaveStatus('待保存…', 'pending');
    if (rootSaveTimer) clearTimeout(rootSaveTimer);
    rootSaveTimer = setTimeout(async () => {
      rootSaveTimer = null;
      setSaveStatus('保存中…', 'saving');
      try {
        const res = await api('/api/admin/menu-root', { method: 'POST', body: { text: rootText, hint: rootHintText } });
        if (res && typeof res.text === 'string') rootText = res.text;
        if (res && typeof res.hint === 'string') rootHintText = res.hint;
        setSaveStatus('已自动保存', 'saved');
        await loadPreview();
      } catch (err) {
        setSaveStatus('保存失败', 'error');
        toast(`保存失败：${errorMessage(err)}`, 'error');
      }
    }, 600);
  };

  const confirmDeleteSelected = async () => {
    const view = resolveView();
    const sel = view.selected;
    if (!sel) return;
    const kids = childrenOf(Number(sel.id));
    const done = await formDialog({
      title: `删除按钮「${botMenuLabel(sel)}」？`,
      description: kids.length ? `将同时删除其下 ${kids.length} 个直接子按钮及全部后代，Bot 菜单即时生效。` : '删除后 Bot 菜单即时生效。',
      submitLabel: '删除',
      tone: 'danger',
      onSubmit: () => api(`/api/admin/menu-items/${sel.id}`, { method: 'DELETE' }),
    });
    if (done !== null) await deleteSelectedNow(true);
  };

  const parseActionCallback = (cb) => {
    if (typeof cb !== 'string' || !cb.startsWith('a:')) return null;
    const rest = cb.slice(2);
    const idx = rest.indexOf(':');
    return idx < 0 ? { cap: rest, args: '' } : { cap: rest.slice(0, idx), args: rest.slice(idx + 1) };
  };

  const duplicateNode = async () => {
    const view = resolveView();
    const sel = view.selected;
    if (!sel) return;
    try {
      const parentId = parentIdOf(sel);
      const siblings = childrenOf(parentId);
      const row = siblings.filter((n) => Number(n.slot) === Number(sel.slot));
      let slot = Number(sel.slot);
      let sort = Number(sel.sort || 10) + 5;
      if (row.length >= 5) {
        slot = siblings.length ? Math.max(...siblings.map((n) => Number(n.slot))) + 1 : 0;
        sort = 10;
      }
      const created = await createNode({
        parent_id: parentId,
        slot,
        sort,
        label: `${sel.label || '按钮'} 副本`,
        icon: sel.icon || '',
        body_text: sel.body_text || '',
        kind: sel.kind || 'submenu',
        payload: sel.payload && typeof sel.payload === 'object' ? JSON.parse(JSON.stringify(sel.payload)) : {},
        visibility: sel.visibility || 'all',
        enabled: sel.enabled !== false,
      });
      botMenuDesigner.selected = Number(created.id);
      toast('已复制按钮');
      paintAll();
    } catch (err) {
      toast(`复制失败：${errorMessage(err)}`, 'error');
    }
  };

  // 输入框左下角 BotMenuButton 文案：与品牌配置共用同一模板（默认 {英文}发现）。
  const currentMenuButtonTemplate = () => {
    if (menuButtonTemplate != null) return menuButtonTemplate;
    return (BOT_SCHEMA.brand && BOT_SCHEMA.brand.menu_button) || brandState.menu_button || '{英文}发现';
  };
  const botMenuButtonLabel = () => {
    if (menuButtonTemplate != null) {
      return botMenuExpandBrand(menuButtonTemplate, BOT_SCHEMA.brand || brandState) || '菜单';
    }
    if (previewRoot && previewRoot.menu_button) return previewRoot.menu_button;
    if (BOT_SCHEMA.menu_button_text) return BOT_SCHEMA.menu_button_text;
    return botMenuExpandBrand(currentMenuButtonTemplate(), BOT_SCHEMA.brand || brandState) || '菜单';
  };
  const selectMenuButton = () => {
    simPreview = null;
    simBackStack = [];
    profileOpen = false;
    botMenuDesigner.menuButton = true;
    botMenuDesigner.selected = null;
    paintPhone();
    paintInspector();
  };
  const openBotMenuButton = () => {
    window.open('/feed', '_blank', 'noopener,noreferrer');
  };
  const scheduleMenuButtonSave = (template) => {
    menuButtonTemplate = template;
    setSaveStatus('待保存…', 'pending');
    if (menuButtonSaveTimer) clearTimeout(menuButtonSaveTimer);
    menuButtonSaveTimer = setTimeout(async () => {
      menuButtonSaveTimer = null;
      setSaveStatus('保存中…', 'saving');
      try {
        const merged = { ...brandState, ...(BOT_SCHEMA.brand || {}) };
        const res = await api('/api/admin/brand', {
          method: 'POST',
          body: {
            name: merged.name || '',
            latin: merged.latin || '',
            official_channel: merged.official_channel || '',
            backup_bot: merged.backup_bot || '',
            menu_button: menuButtonTemplate != null ? menuButtonTemplate : (merged.menu_button || '{英文}发现'),
          },
        });
        const serverBrand = (res && res.brand) || {};
        const tmpl = serverBrand.menu_button || menuButtonTemplate || '{英文}发现';
        menuButtonTemplate = null;
        brandState = { ...brandState, ...serverBrand };
        BOT_SCHEMA.brand = { ...(BOT_SCHEMA.brand || {}), ...serverBrand };
        BOT_SCHEMA.menu_button_text = botMenuExpandBrand(tmpl, BOT_SCHEMA.brand);
        if (previewRoot) previewRoot = { ...previewRoot, menu_button: BOT_SCHEMA.menu_button_text };
        applyBrandChrome(serverBrand);
        const chip = phoneMount.querySelector('.phone-bot-chip');
        if (chip) chip.textContent = botMenuButtonLabel();
        setSaveStatus('已自动保存', 'saved');
        loadPreview();
      } catch (err) {
        setSaveStatus('保存失败', 'error');
        toast(`保存失败：${errorMessage(err)}`, 'error');
      }
    }, 450);
  };
  const privateCommands = () => (BOT_SCHEMA.commands || []).filter((c) => !c.scope || c.scope === 'private');
  const matchComposerCommands = (value) => {
    if (cmdDismissed) return [];
    const v = String(value || '');
    if (!v.startsWith('/') || /\s/.test(v)) return [];
    const q = v.slice(1).toLowerCase();
    return privateCommands().filter((c) => String(c.name || '').toLowerCase().startsWith(q));
  };

  const paintPhone = () => {
    const view = resolveView();
    const { validPath, currentPage, pageButtons, selectedId } = view;
    const screen = h('div', { class: 'phone-screen' });
    const brandLetter = Array.from(String((BOT_SCHEMA.brand && BOT_SCHEMA.brand.name) || brandState.name || 'S'))[0] || 'S';
    // 鼠标滚轮直接滚动手机内聊天/资料内容（不带动整页）。
    screen.addEventListener('wheel', (e) => {
      const scroller = screen.querySelector('.phone-chat, .phone-profile-scroll');
      if (!scroller) return;
      const max = scroller.scrollHeight - scroller.clientHeight;
      if (max <= 0) return;
      scroller.scrollTop = Math.max(0, Math.min(max, scroller.scrollTop + e.deltaY));
      e.preventDefault();
    }, { passive: false });

    if (profileOpen) {
      paintProfilePhone(screen, brandLetter);
      phoneMount.replaceChildren(h('div', { class: 'phone-shell' }, screen));
      return;
    }

    screen.append(h('div', { class: 'phone-chat-head' },
      h('button', {
        type: 'button', class: 'phone-back',
        title: '返回上一级',
        'aria-label': '返回上一级',
        text: '‹',
        disabled: validPath.length === 0 && !simPreview,
        onclick: () => { if (simPreview) closeSimPreview(); else goUp(); },
      }),
      h('div', { class: 'phone-avatar', text: brandLetter, title: '点击查看 Bot 资料页', onclick: () => openBotProfile() }),
      h('div', {
        class: 'phone-chat-title',
        title: simPreview ? '退出实时预览' : '点击查看 Bot 资料页',
        onclick: () => { if (simPreview) exitSimulation(); else openBotProfile(); },
      },
        h('b', { text: `@${botUsername}` }),
        h('span', { text: simPreview ? (simPreview.kind === 'message' ? '消息测试 · 实时返回' : `实时页面 · ${simPreview.label || simPreview.capability || '预览'}`) : 'Bot 主菜单 · 实时预览' })),
      h('span', { class: 'phone-head-ico', text: '🔍' }),
      simPreview
        ? h('button', { type: 'button', class: 'phone-head-exit', text: '↩ 编排', title: '退出实时预览，返回编排', onclick: exitSimulation })
        : h('span', { class: 'phone-head-ico', text: '⋮' })));

    const chat = h('div', { class: 'phone-chat' });
    const isLive = !!simPreview;
    const isMessageLive = isLive && simPreview.kind === 'message';
    // 与 TG 一致：点击内联按钮只是原地 editMessageText，用户发出的消息、引用标题（超级管理员 / 指令）都应保留。
    const outgoingText = isMessageLive && simPreview.input ? simPreview.input : '/start';
    chat.append(h('div', { class: 'phone-out-row' },
      h('div', { class: 'phone-out-bubble' },
        h('span', { text: outgoingText }),
        h('small', { text: '✓✓' }))));

    const card = h('div', { class: `phone-bot-card${isLive ? ' is-live' : ''}` });
    card.append(h('div', { class: 'phone-quote' },
      h('div', { class: 'phone-quote-name', text: '超级管理员' }),
      h('div', { class: 'phone-quote-text', text: isMessageLive && simPreview.input ? simPreview.input : (botMenuDesigner.refText || '/start') })));

    const realPage = simPreview
      ? simPreview.page
      : currentPage
        ? (previewFor === Number(currentPage.id) ? previewPage : null)
        : (previewFor === 'root' ? previewRoot : null);

    // 正文按 Telegram HTML 白名单真实渲染（加粗/斜体/等宽/链接），后台预览与 TG 实际看到的一致。
    let bodyHtml = '';
    if (!currentPage && !simPreview && rootText.trim()) {
      bodyHtml = botMenuExpandBrand(rootText);
    } else if (realPage && typeof realPage.text === 'string' && realPage.text !== '') {
      bodyHtml = realPage.text;
    } else if (simPreview) {
      bodyHtml = '';
    } else if (!currentPage) {
      const latin = (BOT_SCHEMA.brand && BOT_SCHEMA.brand.latin) || brandState.latin || 'SouSou';
      const fallback = `🔍 发送关键词来寻找群组、频道或视频。\n🚀 每月 500万+ 用户用 ${latin} 搜遍全网\n群组 · 频道 · 视频`;
      bodyHtml = botMenuExpandBrand(rootText || '') || fallback;
    } else {
      bodyHtml = botMenuExpandBrand(currentPage.body_text || '') || '加载真实预览中…';
    }
    const textEl = h('div', { class: 'phone-text' });
    renderTelegramHtml(textEl, bodyHtml || '（该页面暂无正文）');
    const textArea = h('div', {
      class: `phone-text-area${simPreview ? ' is-sim' : ''}`,
      title: simPreview ? '实时预览（只读）' : '页面正文在右侧面板编辑',
    }, textEl);
    card.append(textArea);

    // ---- 键盘：直接渲染后端 PageView 行（与 Telegram 完全同源），再用 node_id 映射回可编排节点 ----
    const rows = [];
    const realRows = realPage && Array.isArray(realPage.rows) ? realPage.rows : null;
    const editableIds = new Set(pageButtons.map((n) => Number(n.id)));
    if (simPreview && realRows) {
      for (const r of realRows) {
        const items = (r || []).map((b) => {
          const m = typeof b.callback === 'string' ? b.callback.match(/^m:[^:]+:(\d+)$/) : null;
          return { realBtn: b, navId: b.node_id != null ? Number(b.node_id) : (m ? Number(m[1]) : null) };
        });
        if (items.length) rows.push({ items });
      }
    } else if (realRows) {
      for (const r of realRows) {
        const items = [];
        for (const b of (r || [])) {
          const nid = b.node_id != null ? Number(b.node_id) : null;
          const m = typeof b.callback === 'string' ? b.callback.match(/^m:[^:]+:(\d+)$/) : null;
          if (nid != null && editableIds.has(nid) && byId.has(nid)) {
            const node = byId.get(nid);
            items.push({ node, displayText: b.text || botMenuLabel(node), realBtn: b });
          } else {
            items.push({ realBtn: b, navId: nid != null ? nid : (m ? Number(m[1]) : null) });
          }
        }
        if (items.length) rows.push({ items });
      }
      // 停用的直接子节点：TG 不下发，但编排器需要可见可编辑（追加为“停用”行）
      const seen = new Set();
      for (const r of rows) for (const it of r.items) if (it.node) seen.add(Number(it.node.id));
      const hiddenNodes = pageButtons.filter((n) => !seen.has(Number(n.id)));
      const bySlot = new Map();
      for (const n of hiddenNodes) {
        const sl = Number(n.slot) || 0;
        if (!bySlot.has(sl)) bySlot.set(sl, []);
        bySlot.get(sl).push(n);
      }
      for (const list of [...bySlot.entries()].sort((x, y) => x[0] - y[0]).map((e) => e[1])) {
        rows.push({ items: list.map((node) => ({ node, displayText: botMenuLabel(node), disabledExtra: true })) });
      }
    } else if (!simPreview) {
      // 预览尚未返回：先用菜单树子节点兜底渲染
      const bySlot = new Map();
      for (const n of pageButtons) {
        const sl = Number(n.slot) || 0;
        if (!bySlot.has(sl)) bySlot.set(sl, []);
        bySlot.get(sl).push(n);
      }
      for (const list of [...bySlot.entries()].sort((x, y) => x[0] - y[0]).map((e) => e[1])) {
        rows.push({ items: list.map((node) => ({ node, displayText: botMenuLabel(node) })) });
      }
    }

    const kb = h('div', { class: 'phone-kb' });
    const rowEls = [];
    let suppressClickUntil = 0;
    const nodeRowsData = () => {
      const out = [];
      for (const r of rows) {
        const nodes = r.items
          .filter((it) => it.node)
          .map((it) => byId.get(Number(it.node.id)) || it.node)
          .filter(Boolean);
        if (nodes.length) out.push(nodes);
      }
      return out;
    };
    const realButtonClick = (b, navId) => {
      const isLink = b.kind === 'url' || b.kind === 'webapp';
      if (isLink) {
        const u = safeUrl(b.url || '');
        if (u) window.open(u, '_blank', 'noopener,noreferrer');
        return;
      }
      const act = parseActionCallback(b.callback);
      if (navId != null) {
        if (navId === 0) { exitSimulation(); goRoot(); return; }
        const target = byId.get(Number(navId));
        if (target) {
          executeDesignerNodeClick(target);
          return;
        }
      }
      if (act) {
        if (act.cap === 'nav.start') { exitSimulation(); goRoot(); return; }
        openCapabilityPreview(act.cap, act.args, b.text);
        return;
      }
      if (typeof b.callback === 'string' && b.callback.startsWith('s:')) {
        openSearchCallbackPreview(b.callback);
        return;
      }
      toast(`真实交互按钮：${b.text}`);
    };

    for (const row of rows) {
      const rowEl = h('div', { class: 'phone-kb-row', dataset: { cols: String(row.items.length) } });
      rowEls.push(rowEl);
      for (const entry of row.items) {
        const node = entry.node || null;
        if (!node) {
          const b = entry.realBtn || {};
          const isLink = b.kind === 'url' || b.kind === 'webapp';
          const btn = h('button', {
            type: 'button',
            class: `phone-kb-btn is-real${isLink ? ' is-link' : ''}`,
            dataset: { real: '1' },
            title: b.callback ? `Telegram 真实交互 · ${b.callback}` : (b.url ? `Telegram 真实交互 · ${b.url}` : 'Telegram 真实交互'),
          });
          btn.append(h('span', { class: 'kb-label', text: b.text || '（空）' }));
          btn._botBtn = { b, navId: entry.navId };
          btn.addEventListener('click', (e) => { e.stopPropagation(); realButtonClick(b, entry.navId); });
          rowEl.append(btn);
          continue;
        }
        const id = Number(node.id);
        const container = isContainer(node);
        const labelText = entry.displayText || botMenuLabel(node) || '（未命名）';
        const btn = h('button', {
          type: 'button',
          dataset: { id: String(id) },
          class: `phone-kb-btn${selectedId === id ? ' is-selected' : ''}${node.enabled === false ? ' is-off' : ''}${container ? ' is-container' : ''}`,
          title: `${botMenuLabel(node)} · ${botMenuTargetSummary(node, childrenOf(id).length)}${node.enabled === false ? ' · 已停用（TG 不下发）' : ''}`,
        });
        btn.append(h('span', { class: 'kb-label', text: labelText }));
        if (node.enabled === false) btn.append(h('span', { class: 'kb-off-tag', text: '停用' }));
        if (container || nodeHasPage(node)) {
          btn.append(h('span', {
            class: 'kb-drill', title: container ? '进入下一层' : '打开此页面', text: '›',
          }));
        }
        btn.addEventListener('click', (e) => {
          e.stopPropagation();
          if (Date.now() < suppressClickUntil) return;
          executeDesignerNodeClick(node);
        });

        let pressTimer = null;
        let pressStart = null;
        let dragging = false;
        let ghost = null;
        let grabX = 0;
        let grabY = 0;
        let currentPlan = null;
        let dropLine = null;

        const clearHighlights = () => {
          rowEls.forEach((el) => el.classList.remove('is-drop-row'));
          rowEls.forEach((el) => el.querySelectorAll('.phone-kb-btn').forEach((b) => b.classList.remove('drop-before', 'drop-after')));
          if (dropLine) { dropLine.remove(); dropLine = null; }
        };
        const computePlan = (x, y) => {
          const el = document.elementFromPoint(x, y);
          const over = el && el.closest ? el.closest('.phone-kb-btn[data-id]') : null;
          const nodeBtnEls = Array.from(kb.querySelectorAll('.phone-kb-btn[data-id]')).filter((b) => Number(b.dataset.id) !== id);
          if (!nodeBtnEls.length) return null;
          if (over) {
            const overId = Number(over.dataset.id);
            if (overId !== id) {
              const targetRow = nodeRowsData().find((r) => r.some((n) => Number(n.id) === overId));
              const count = targetRow ? targetRow.filter((n) => Number(n.id) !== id).length : 0;
              if (count >= 5) return { type: 'new-row', anchorId: overId, side: 'after' };
              const rect = over.getBoundingClientRect();
              return { type: 'join', anchorId: overId, side: x > rect.left + rect.width / 2 ? 'after' : 'before', overBtn: over };
            }
          }
          let chosen = null;
          for (const b of nodeBtnEls) {
            const r = b.getBoundingClientRect();
            if (y < r.top + r.height * 0.5) { chosen = { anchorId: Number(b.dataset.id), side: 'before' }; break; }
          }
          if (!chosen) {
            const last = nodeBtnEls[nodeBtnEls.length - 1];
            chosen = { anchorId: Number(last.dataset.id), side: 'after' };
          }
          return { type: 'new-row', anchorId: chosen.anchorId, side: chosen.side };
        };
        const paintPlan = (plan) => {
          clearHighlights();
          if (!plan) return;
          if (plan.type === 'join') {
            const anchorEl = kb.querySelector(`.phone-kb-btn[data-id="${plan.anchorId}"]`);
            const anchorRow = anchorEl ? anchorEl.closest('.phone-kb-row') : null;
            if (anchorRow) anchorRow.classList.add('is-drop-row');
            if (plan.overBtn) plan.overBtn.classList.add(plan.side === 'before' ? 'drop-before' : 'drop-after');
          } else {
            dropLine = h('div', { class: 'phone-kb-drop-line' });
            const anchorEl = kb.querySelector(`.phone-kb-btn[data-id="${plan.anchorId}"]`);
            const anchorRow = anchorEl ? anchorEl.closest('.phone-kb-row') : null;
            if (anchorRow) kb.insertBefore(dropLine, plan.side === 'before' ? anchorRow : anchorRow.nextSibling);
            else kb.append(dropLine);
          }
        };
        const cleanupDrag = () => {
          clearHighlights();
          if (ghost) { ghost.remove(); ghost = null; }
          btn.classList.remove('is-dragging');
          document.removeEventListener('pointermove', onMove);
          document.removeEventListener('pointerup', onUp);
          document.removeEventListener('pointercancel', onCancel);
        };
        const applyDrop = async () => {
          const plan = currentPlan;
          if (!plan) return;
          const a = byId.get(id);
          if (!a) return;
          const cleanRows = nodeRowsData()
            .map((r) => r.filter((n) => Number(n.id) !== id))
            .filter((r) => r.length > 0);
          if (plan.type === 'join') {
            const targetRow = cleanRows.find((r) => r.some((n) => Number(n.id) === plan.anchorId));
            if (!targetRow) {
              cleanRows.push([a]);
            } else {
              const pos = targetRow.findIndex((n) => Number(n.id) === plan.anchorId);
              targetRow.splice(plan.side === 'after' ? pos + 1 : pos, 0, a);
            }
          } else {
            const rowIdx = cleanRows.findIndex((r) => r.some((n) => Number(n.id) === plan.anchorId));
            if (rowIdx < 0) {
              cleanRows.push([a]);
            } else {
              cleanRows.splice(plan.side === 'before' ? rowIdx : rowIdx + 1, 0, [a]);
            }
          }
          try {
            await persistRowLayout(cleanRows);
            toast('位置已保存');
            paintAll();
          } catch (err) {
            toast(`位置保存失败：${errorMessage(err)}`, 'error');
          }
        };
        const onMove = (e) => {
          if (!dragging) return;
          if (ghost) {
            ghost.style.left = `${e.clientX - grabX}px`;
            ghost.style.top = `${e.clientY - grabY}px`;
          }
          currentPlan = computePlan(e.clientX, e.clientY);
          paintPlan(currentPlan);
        };
        const onUp = () => {
          if (!dragging) return;
          dragging = false;
          const plan = currentPlan;
          cleanupDrag();
          suppressClickUntil = Date.now() + 320;
          if (plan) applyDrop();
        };
        const onCancel = () => {
          if (pressTimer) { clearTimeout(pressTimer); pressTimer = null; }
          if (dragging) {
            dragging = false;
            cleanupDrag();
          }
          pressStart = null;
        };
        const activateDrag = (e) => {
          if (simPreview) return;
          dragging = true;
          suppressClickUntil = Date.now() + 450;
          const rect = btn.getBoundingClientRect();
          grabX = e.clientX - rect.left;
          grabY = e.clientY - rect.top;
          ghost = h('div', {
            class: 'phone-drag-ghost',
            text: btn.textContent.replace('›', '').trim(),
            style: { width: `${rect.width}px`, left: `${rect.left}px`, top: `${rect.top}px` },
          });
          document.body.append(ghost);
          btn.classList.add('is-dragging');
          currentPlan = null;
          document.addEventListener('pointermove', onMove);
          document.addEventListener('pointerup', onUp);
          document.addEventListener('pointercancel', onCancel);
        };
        btn.addEventListener('pointerdown', (e) => {
          if (simPreview || e.button !== 0) return;
          pressStart = { x: e.clientX, y: e.clientY };
          if (pressTimer) clearTimeout(pressTimer);
          pressTimer = setTimeout(() => {
            if (!pressStart) return;
            activateDrag({ clientX: pressStart.x, clientY: pressStart.y });
          }, 280);
          if (btn.setPointerCapture) { try { btn.setPointerCapture(e.pointerId); } catch (_) { /* ignore */ } }
        });
        btn.addEventListener('pointermove', (e) => {
          if (!pressStart || dragging) return;
          if (Math.hypot(e.clientX - pressStart.x, e.clientY - pressStart.y) > 6) {
            if (pressTimer) { clearTimeout(pressTimer); pressTimer = null; }
            pressStart = null;
          }
        });
        btn.addEventListener('pointerup', () => {
          if (dragging) return;
          if (pressTimer) { clearTimeout(pressTimer); pressTimer = null; }
          pressStart = null;
        });
        btn.addEventListener('pointercancel', onCancel);
        rowEl.append(btn);
      }
      kb.append(rowEl);
    }
    if (rows.length) card.append(kb);
    chat.append(card);
    // /start 真实流程 = 第一条欢迎语（含内联菜单）+ 第二条输入框提示（携带 ReplyKeyboardMarkup）。
    if (!currentPage && !simPreview) {
      const hintTpl = rootHintText.trim() ? rootHintText : ((BOT_SCHEMA.body_templates && BOT_SCHEMA.body_templates.start_hint) || '');
      const hintText = rootHintText.trim()
        ? botMenuPlainText(botMenuExpandBrand(rootHintText)).trim()
        : ((previewRoot && previewRoot.hint_text) || botMenuPlainText(botMenuExpandBrand(hintTpl))).trim();
      if (hintText) {
        chat.append(h('div', { class: 'phone-bot-card phone-hint-card' },
          h('div', { class: 'phone-text-area' },
            h('div', { class: 'phone-text', text: hintText }))));
      }
    }
    screen.append(chat);

    const cmdPop = h('div', { class: 'phone-cmd-pop', role: 'listbox', 'aria-label': '命令列表', hidden: true });
    const renderCmdRows = (items) => {
      cmdPop.replaceChildren(...items.map((c, i) => h('button', {
        type: 'button', role: 'option', class: `phone-cmd-item${i === cmdPopupIndex ? ' is-active' : ''}`,
        onmousedown: (e) => e.preventDefault(),
        onclick: () => pickCommand(c.name),
      }, h('span', { class: 'phone-cmd-name', text: `/${c.name}` }), h('span', { class: 'phone-cmd-desc', text: botMenuExpandBrand(c.description || '') }))));
    };
    const refreshCmdPopup = () => {
      const items = matchComposerCommands(composerInput.value);
      if (cmdPopupIndex >= items.length) cmdPopupIndex = 0;
      cmdPop.hidden = !items.length;
      renderCmdRows(items);
    };
    const pickCommand = (name) => {
      composerDraft = '';
      cmdDismissed = false;
      cmdPopupIndex = 0;
      sendSimulatorInput(`/${name}`);
    };
    const collapseKeyboardWhileTyping = () => {
      if (!keyboardOpen) return false;
      const caret = composerInput.selectionStart == null ? composerInput.value.length : composerInput.selectionStart;
      keyboardOpen = false;
      try { localStorage.setItem('sousou.bot.keyboard_open', '0'); } catch (_) { /* ignore */ }
      composerDraft = composerInput.value;
      paintPhone();
      requestAnimationFrame(() => {
        const next = phoneMount.querySelector('.phone-input');
        if (next) {
          next.focus({ preventScroll: true });
          try { next.setSelectionRange(caret, caret); } catch (_) { /* ignore */ }
        }
      });
      return true;
    };
    const composerInput = h('input', {
      type: 'text',
      class: 'phone-input',
      value: composerDraft,
      placeholder: keyboardOpen ? (BOT_SCHEMA.input_field_placeholder || '🔍 输入关键词搜索...') : '输入消息...',
      'aria-label': '在预览手机中输入消息或命令',
      autocomplete: 'off',
    });
    composerInput.addEventListener('input', () => {
      composerDraft = composerInput.value;
      cmdDismissed = false;
      cmdPopupIndex = 0;
      // 输入任何内容即折叠展开的 ReplyKeyboard（保留焦点与光标）。
      if (composerInput.value !== '' && keyboardOpen && collapseKeyboardWhileTyping()) return;
      refreshCmdPopup();
    });
    composerInput.addEventListener('keydown', (e) => {
      const items = matchComposerCommands(composerInput.value);
      if (items.length) {
        if (e.key === 'ArrowDown') {
          e.preventDefault();
          cmdPopupIndex = (cmdPopupIndex + 1) % items.length;
          refreshCmdPopup();
          return;
        }
        if (e.key === 'ArrowUp') {
          e.preventDefault();
          cmdPopupIndex = (cmdPopupIndex - 1 + items.length) % items.length;
          refreshCmdPopup();
          return;
        }
        if (e.key === 'Tab') {
          e.preventDefault();
          const hit = items[Math.min(cmdPopupIndex, items.length - 1)];
          composerInput.value = `/${hit.name}`;
          composerDraft = composerInput.value;
          cmdPopupIndex = 0;
          refreshCmdPopup();
          return;
        }
        if (e.key === 'Escape') {
          e.preventDefault();
          cmdDismissed = true;
          refreshCmdPopup();
          return;
        }
        if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
          e.preventDefault();
          const hit = items[Math.min(cmdPopupIndex, items.length - 1)];
          pickCommand(hit.name);
          return;
        }
      }
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        const value = composerInput.value;
        composerDraft = '';
        cmdDismissed = false;
        sendSimulatorInput(value);
      }
    });
    if (composerDraft) refreshCmdPopup();
    const tgIco = (children) => s('svg', {
      viewBox: '0 0 24 24', width: 19, height: 19, fill: 'none', stroke: 'currentColor',
      'stroke-width': 1.7, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true',
    }, ...children);
    const menuBtn = h('button', {
      type: 'button',
      class: `phone-bot-chip${botMenuDesigner.menuButton ? ' is-selected' : ''}`,
      title: 'BotMenuButton（setChatMenuButton）：点击选中并在右侧编辑；右键可打开 MiniApp',
      'aria-label': `左下角按钮 ${botMenuButtonLabel()}`,
      text: botMenuButtonLabel(),
      onclick: (e) => { e.stopPropagation(); selectMenuButton(); },
    });
    const attachBtn = h('button', {
      type: 'button', class: 'phone-input-ico', title: '附件（Telegram 客户端原生按钮）', 'aria-label': '附件',
      onclick: () => toast('附件按钮由 Telegram 客户端提供，不属于 Bot 配置'),
    }, tgIco([s('path', { d: 'M21.4 11.05 12.2 20.25a5.5 5.5 0 0 1-7.78-7.78l9.2-9.2a3.67 3.67 0 1 1 5.18 5.19l-9.19 9.2a1.83 1.83 0 0 1-2.59-2.6l8.49-8.48' })]));
    const emojiBtn = h('button', {
      type: 'button', class: 'phone-input-ico', title: '表情（Telegram 客户端原生按钮）', 'aria-label': '表情',
      onclick: () => toast('表情面板由 Telegram 客户端提供'),
    }, tgIco([s('circle', { cx: 12, cy: 12, r: 9 }), s('path', { d: 'M8.4 14.2c.9 1.4 2.1 2.1 3.6 2.1s2.7-.7 3.6-2.1M9 9.6h.01M15 9.6h.01' })]));
    const kbToggle = h('button', {
      type: 'button',
      class: `phone-input-ico phone-kb-toggle${keyboardOpen ? ' is-open' : ''}`,
      title: keyboardOpen ? '收起键盘（ReplyKeyboardMarkup）' : '展开键盘（ReplyKeyboardMarkup）',
      'aria-label': keyboardOpen ? '收起键盘' : '展开键盘',
      onclick: () => {
        keyboardOpen = !keyboardOpen;
        try { localStorage.setItem('sousou.bot.keyboard_open', keyboardOpen ? '1' : '0'); } catch (_) { /* ignore */ }
        paintPhone();
      },
    }, keyboardOpen
      ? tgIco([s('rect', { x: 3, y: 5, width: 18, height: 14, rx: 3 }), s('path', { d: 'm8 10.5 4 4 4-4' })])
      : tgIco([s('rect', { x: 3, y: 5, width: 18, height: 14, rx: 3 }), s('path', { d: 'M8 10h.01M12 10h.01M16 10h.01M8 14h.01M12 14h.01M16 14h.01' })]));
    const micBtn = h('button', {
      type: 'button', class: 'phone-input-ico', title: '语音消息（Telegram 客户端原生按钮）', 'aria-label': '语音消息',
      onclick: () => toast('麦克风由 Telegram 客户端提供，不属于 Bot 配置'),
    }, tgIco([s('rect', { x: 9, y: 3, width: 6, height: 11, rx: 3 }), s('path', { d: 'M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21' })]));
    const replyItems = BOT_SCHEMA.reply_keyboard || [];
    const replyRow = keyboardOpen && replyItems.length
      ? h('div', { class: 'phone-reply-kb' }, replyItems.map((item) => h('button', {
          type: 'button', class: 'phone-reply-btn', text: item.label, title: `ReplyKeyboardMarkup → ${item.capability}`,
          onclick: () => sendSimulatorInput(item.label),
        })))
      : null;
    // 与 Telegram 客户端一致：合并态（收起键盘）右侧 3 个按钮（展开键盘 / 表情 / 麦克风）；
    // 展开态隐藏表情按钮，仅保留收起键盘 / 麦克风。
    screen.append(h('div', { class: 'phone-composer-wrap' },
      cmdPop,
      h('div', { class: 'phone-compose' }, menuBtn, attachBtn, composerInput, kbToggle, keyboardOpen ? null : emojiBtn, micBtn),
      replyRow));

    screen.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      if (e.target.closest('input, textarea')) return;
      const fresh = resolveView();
      const x = e.clientX;
      const y = e.clientY;
      if (simPreview) {
        const items = [{ label: `ℹ️ 实时预览：${simPreview.label || simPreview.capability || '页面'}（只读）`, run: () => {} }];
        if (simBackStack.length) items.push({ label: '‹ 上一层', run: closeSimPreview });
        items.push({ label: '↩ 返回编排', run: exitSimulation });
        showContextMenu(x, y, items);
        return;
      }
      const chipEl = e.target.closest('.phone-bot-chip');
      if (chipEl) {
        if (!botMenuDesigner.menuButton) {
          simPreview = null;
          simBackStack = [];
          botMenuDesigner.menuButton = true;
          botMenuDesigner.selected = null;
          paintPhone();
          paintInspector();
        }
        showContextMenu(x, y, [
          { label: '✏️ 编辑按钮标题', run: () => { const inp = inspectorMount.querySelector('[aria-label="按钮标题"]'); if (inp) { inp.focus(); inp.select(); } } },
          { label: '🌐 打开 MiniApp', run: openBotMenuButton },
          { label: '↩ 恢复默认标题', run: () => { const d = '{英文}发现'; menuButtonTemplate = d; const inp = inspectorMount.querySelector('[aria-label="按钮标题"]'); if (inp) inp.value = d; const chip = phoneMount.querySelector('.phone-bot-chip'); if (chip) chip.textContent = botMenuButtonLabel(); paintInspector(); scheduleMenuButtonSave(d); } },
        ]);
        return;
      }
      const btnEl = e.target.closest('.phone-kb-btn[data-id]');
      if (btnEl) {
        const id = Number(btnEl.dataset.id);
        const node = byId.get(id);
        if (node) {
          if (Number(botMenuDesigner.selected) !== id) selectNode(id);
          const items = [
            { label: '＋ 在右侧添加按钮', run: () => addSibling('right') },
            { label: '＋ 在下方创建按钮', run: () => addSibling('below') },
            { label: '＋ 创建内部按钮', run: () => addChildToNode(id) },
          ];
          if (nodeHasPage(node)) items.push({ label: '👁 打开此页面', run: () => executeDesignerNodeClick(node) });
          items.push({ label: '👯 复制按钮', run: duplicateNode });
          items.push({
            label: node.enabled === false ? '✅ 启用按钮（TG 将下发）' : '⏸ 停用按钮（TG 不下发）',
            run: async () => { node.enabled = node.enabled === false; await persistNode(id); paintAll(); },
          });
          items.push({
            label: `👁 可见范围：${node.visibility === 'private' ? '仅私聊' : '全部'}（点击切换）`,
            run: async () => { node.visibility = node.visibility === 'private' ? 'all' : 'private'; await persistNode(id); paintAll(); },
          });
          if (isContainer(node)) items.push({ label: '↳ 打开此层', run: () => openNode(node) });
          if (fresh.validPath.length) items.push({ label: '↩ 返回上一级', run: goUp });
          if (fresh.validPath.length) items.push({ label: '⌂ 回到根菜单', run: goRoot });
          items.push({ label: '🗑 删除按钮', danger: true, run: confirmDeleteSelected });
          showContextMenu(x, y, items);
          return;
        }
      }
      const realEl = e.target.closest('.phone-kb-btn.is-real');
      if (realEl) {
        const payload = realEl._botBtn || {};
        const b = payload.b || {};
        const act = parseActionCallback(b.callback);
        const items = [{ label: 'ℹ️ Telegram 真实按钮（点击执行 / 实时渲染）', run: () => {} }];
        if (act) items.push({ label: `👁 实时预览能力 · ${act.cap}`, run: () => openCapabilityPreview(act.cap, act.args, b.text) });
        if (payload.navId != null) items.push({ label: '↪ 打开对应菜单节点', run: () => realButtonClick(b, payload.navId) });
        if (b.kind === 'url' || b.kind === 'webapp') items.push({ label: '🔗 打开链接', run: () => realButtonClick(b, payload.navId) });
        showContextMenu(x, y, items);
        return;
      }
      const textArea = e.target.closest('.phone-text-area');
      if (textArea) {
        const items = [
          { label: '＋ 在当前层下方创建按钮', run: () => addSibling('below') },
        ];
        if (fresh.currentPage) items.push({ label: `＋ 为「${fresh.currentPage.label}」创建内部按钮`, run: () => addChildToNode(fresh.currentPage.id) });
        if (fresh.validPath.length) items.push({ label: '↩ 返回上一级', run: goUp });
        if (fresh.validPath.length) items.push({ label: '⌂ 回到根菜单', run: goRoot });
        showContextMenu(x, y, items);
        return;
      }
      const emptyItems = [{ label: '＋ 在当前层创建按钮（整行）', run: () => addSibling('below') }];
      if (fresh.currentPage) emptyItems.push({ label: `＋ 为「${fresh.currentPage.label}」创建内部按钮`, run: () => addChildToNode(fresh.currentPage.id) });
      if (fresh.validPath.length) {
        emptyItems.push({ label: '↩ 返回上一级', run: goUp });
        emptyItems.push({ label: '⌂ 回到根菜单', run: goRoot });
      }
      showContextMenu(x, y, emptyItems);
    });

    phoneMount.replaceChildren(h('div', { class: 'phone-shell' }, screen));
    if (simPreview && simPreview.kind === 'message') {
      requestAnimationFrame(() => {
        const chatEl = phoneMount.querySelector('.phone-chat');
        if (chatEl) chatEl.scrollTop = chatEl.scrollHeight;
      });
    }
  };

  let helpPop = null;
  const closeHelpPop = () => {
    if (helpPop) { helpPop.remove(); helpPop = null; }
  };
  const showHelpPop = (anchor, text) => {
    closeHelpPop();
    if (!text) return;
    const pop = h('div', { class: 'bot-help-pop', role: 'tooltip', text });
    document.body.append(pop);
    const rect = anchor.getBoundingClientRect();
    const pr = pop.getBoundingClientRect();
    pop.style.left = `${Math.max(8, Math.min(window.innerWidth - pr.width - 8, rect.left))}px`;
    pop.style.top = `${Math.min(window.innerHeight - pr.height - 8, rect.bottom + 6)}px`;
    helpPop = pop;
    setTimeout(() => {
      document.addEventListener('click', closeHelpPop, { capture: true, once: true });
      const onKey = (e) => { if (e.key === 'Escape') { closeHelpPop(); document.removeEventListener('keydown', onKey, true); } };
      document.addEventListener('keydown', onKey, true);
    }, 0);
  };
  const helpDot = (text) => {
    const b = h('button', { type: 'button', class: 'bot-help-dot', text: '?', 'aria-label': '查看说明', title: '帮助' });
    b.addEventListener('click', (e) => {
      e.stopPropagation();
      if (helpPop && helpPop._owner === b) { closeHelpPop(); return; }
      showHelpPop(b, text);
      if (helpPop) helpPop._owner = b;
    });
    return b;
  };
  const sectionTitle = (title, helpText) => h('div', { class: 'bot-section-title' },
    h('span', { text: title }),
    helpText ? helpDot(helpText) : null);

  const BOT_VAR_CLASS = { '品牌': 'var-brand', '英文': 'var-latin', '频道': 'var-channel', '备用': 'var-backup' };
  const botTokenCanon = (key) => {
    const k = String(key || '').trim();
    if (k === 'brand') return '品牌';
    if (k === 'latin') return '英文';
    if (k === 'channel') return '频道';
    if (k === 'backup') return '备用';
    return k;
  };
  const botVarMap = () => {
    const map = new Map();
    for (const v of BOT_BRAND_VARS) {
      const key = v.token.slice(1, -1);
      map.set(key, { key, label: v.label, description: '系统设置 → 品牌配置', kind: 'config' });
    }
    for (const v of ((BOT_SCHEMA.body_vars && BOT_SCHEMA.body_vars.dynamic) || [])) {
      map.set(v.key, { ...v, kind: 'dynamic' });
    }
    return map;
  };
  const botDynamicVarsFor = (templateKey) => {
    if (!templateKey) return [];
    const dyn = (BOT_SCHEMA.body_vars && BOT_SCHEMA.body_vars.dynamic) || [];
    return dyn.filter((v) => Array.isArray(v.templates) && v.templates.includes(templateKey));
  };
  const templateKeyForNode = (node) => {
    if (!node) return '';
    const p = node.payload && typeof node.payload === 'object' ? node.payload : {};
    switch (node.kind) {
      case 'submenu': return 'submenu';
      case 'builtin': {
        const page = String(p.page || '');
        return page === 'earn_invite' ? 'me_invite' : page;
      }
      case 'hot_keywords': return 'hot_keywords';
      case 'category_list': return 'category_list';
      case 'ranking_index': return 'ranking_index';
      case 'ranking_board': return 'ranking_board';
      case 'page': return 'help';
      case 'action':
        if (p.action === 'me') return 'me_overview';
        if (p.action === 'earn') return 'earn';
        if (p.action === 'group_manage') return 'me_assets_group';
        if (p.action === 'channel_manage') return 'me_assets_channel';
        return '';
      default: return '';
    }
  };

  const botConfigValue = (key) => {
    const b = BOT_SCHEMA.brand || brandState || {};
    switch (key) {
      case '品牌': return String(b.name || '');
      case '英文': return String(b.latin || '');
      case '频道': return String(b.official_channel || '');
      case '备用': return String(b.backup_bot || '');
      default: return '';
    }
  };
  const botConfigValueMap = () => {
    const out = {};
    for (const v of BOT_BRAND_VARS) {
      const key = v.token.slice(1, -1);
      out[key] = botConfigValue(key);
    }
    return out;
  };

  /** 行内 Token 编辑器：普通文字可编辑；{变量} 为不可编辑原子胶囊（显示变量当前内容，未配置/无结果时显示变量定义名）。 */
  const makeTokenEditor = ({ value = '', placeholder = '', ariaLabel = '页面正文', onInput, onBlur } = {}) => {
    const varMap = botVarMap();
    const varValues = new Map(Object.entries(botConfigValueMap()));
    const editor = h('div', {
      class: 'bot-token-editor',
      contenteditable: 'true',
      role: 'textbox',
      'aria-multiline': 'true',
      'aria-label': ariaLabel,
      'data-placeholder': placeholder || '',
      spellcheck: 'false',
    });
    const wrap = h('div', { class: 'bot-body-editor' }, editor);
    let composing = false;
    let savedRange = null;

    const tokenDisplayText = (key) => {
      const raw = varValues.get(key);
      const text = botMenuPlainText(String(raw == null ? '' : raw));
      if (!text.trim()) return key;
      return text.replace(/\n{3,}/g, '\n\n');
    };
    const decorateToken = (span) => {
      const key = span.dataset.token || '';
      const spec = varMap.get(key);
      const raw = botMenuPlainText(String(varValues.get(key) == null ? '' : varValues.get(key))).trim();
      span.textContent = tokenDisplayText(key);
      span.title = `${spec ? (spec.label || key) + ' · ' + key : key}${spec && spec.description ? ' · ' + spec.description : ''}${raw ? ' · 当前内容：' + (raw.length > 120 ? raw.slice(0, 120) + '…' : raw) : ' · 未配置 / 暂无内容'}`;
    };
    const tokenSpan = (rawKey) => {
      const canonical = botTokenCanon(rawKey);
      const spec = varMap.get(canonical);
      const span = document.createElement('span');
      const cls = spec && spec.kind === 'dynamic' ? 'var-dynamic' : (BOT_VAR_CLASS[canonical] || 'var-config');
      span.className = `bot-token ${cls}`;
      span.setAttribute('contenteditable', 'false');
      span.dataset.token = canonical;
      decorateToken(span);
      return span;
    };
    const TG_EDITOR_TAGS = {
      b: { dom: 'strong', group: 'b' },
      strong: { dom: 'strong', group: 'b' },
      i: { dom: 'em', group: 'i' },
      em: { dom: 'em', group: 'i' },
      u: { dom: 'u', group: 'u' },
      s: { dom: 's', group: 's' },
      strike: { dom: 's', group: 's' },
      del: { dom: 's', group: 's' },
      code: { dom: 'code', group: 'code' },
      pre: { dom: 'pre', group: 'pre' },
      blockquote: { dom: 'blockquote', group: 'blockquote' },
      a: { dom: 'a', group: 'a' },
    };
    const escapeTgText = (txt) => String(txt).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
    const escapeTgAttr = (txt) => String(txt).replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
    const appendPlainText = (container, text) => {
      const decoded = decodeTelegramEntities(String(text == null ? '' : text));
      if (decoded) container.append(document.createTextNode(decoded));
    };
    // 解析 Telegram HTML 标签为行内格式 DOM（加粗/斜体/等宽/下划线/删除线/链接/换行），
    // 同时把 {变量} 解析为不可编辑 token；未知标签按普通文字显示，保存时自动转义。
    const appendParsed = (parent, text) => {
      const str = String(text == null ? '' : text).replace(/\r\n/g, '\n');
      const stack = [{ group: '', el: parent }];
      const cur = () => stack[stack.length - 1].el;
      let i = 0;
      while (i < str.length) {
        const rest = str.slice(i);
        const special = rest.search(/[<{]/);
        if (special < 0) { appendPlainText(cur(), rest); break; }
        if (special > 0) { appendPlainText(cur(), rest.slice(0, special)); i += special; continue; }
        if (str[i] === '<') {
          const tm = /^<(\/?)([a-zA-Z0-9]+)([^>]*)>/.exec(rest);
          if (tm) {
            const closing = tm[1] === '/';
            const rawTag = tm[2].toLowerCase();
            if (rawTag === 'br') {
              cur().append(document.createElement('br'));
              i += tm[0].length;
              continue;
            }
            const spec = TG_EDITOR_TAGS[rawTag];
            if (spec) {
              i += tm[0].length;
              if (!closing) {
                const el = document.createElement(spec.dom);
                if (rawTag === 'a') {
                  const hm = /href\s*=\s*["']([^"']+)["']/i.exec(tm[3] || '');
                  const href = hm ? safeUrl(hm[1]) : null;
                  if (href) {
                    el.setAttribute('href', href);
                    el.setAttribute('target', '_blank');
                    el.setAttribute('rel', 'noopener noreferrer');
                  }
                }
                cur().append(el);
                stack.push({ group: spec.group, el });
              } else {
                for (let k = stack.length - 1; k >= 1; k -= 1) {
                  if (stack[k].group === spec.group) { stack.length = k; break; }
                }
              }
              continue;
            }
          }
          appendPlainText(cur(), '<');
          i += 1;
          continue;
        }
        const tm = /^\{([^{}\n]{1,32})\}/.exec(rest);
        if (tm) {
          const canonical = botTokenCanon(tm[1]);
          if (varMap.has(canonical)) {
            cur().append(tokenSpan(canonical));
            i += tm[0].length;
            continue;
          }
        }
        appendPlainText(cur(), '{');
        i += 1;
      }
    };
    const serializeChildren = (node) => {
      let out = '';
      for (const child of node.childNodes) {
        if (child.nodeType === Node.TEXT_NODE) {
          const raw = (child.nodeValue || '').replace(/\u200b/g, '').replace(/\u00a0/g, ' ');
          out += escapeTgText(raw);
        } else if (child.nodeType === Node.ELEMENT_NODE) {
          if (child.classList.contains('bot-token')) {
            out += '{' + (child.dataset.token || child.textContent || '') + '}';
          } else if (child.tagName === 'BR') {
            out += '<br>';
          } else if (child.tagName === 'STRONG' || child.tagName === 'B') {
            out += '<b>' + serializeChildren(child) + '</b>';
          } else if (child.tagName === 'EM' || child.tagName === 'I') {
            out += '<i>' + serializeChildren(child) + '</i>';
          } else if (child.tagName === 'U') {
            out += '<u>' + serializeChildren(child) + '</u>';
          } else if (child.tagName === 'S' || child.tagName === 'STRIKE' || child.tagName === 'DEL') {
            out += '<s>' + serializeChildren(child) + '</s>';
          } else if (child.tagName === 'CODE') {
            out += '<code>' + serializeChildren(child) + '</code>';
          } else if (child.tagName === 'PRE') {
            out += '<pre>' + serializeChildren(child) + '</pre>';
          } else if (child.tagName === 'BLOCKQUOTE') {
            out += '<blockquote>' + serializeChildren(child) + '</blockquote>';
          } else if (child.tagName === 'A') {
            const href = escapeTgAttr(child.getAttribute('href') || '');
            out += `<a href="${href}">${serializeChildren(child)}</a>`;
          } else {
            const isBlock = child.tagName === 'DIV' || child.tagName === 'P';
            if (isBlock && out && !out.endsWith('\n')) out += '\n';
            out += serializeChildren(child);
          }
        }
      }
      return out;
    };
    const serialize = () => serializeChildren(editor);
    const syncEmpty = () => editor.classList.toggle('is-empty', serialize().length === 0);
    const emit = () => {
      syncEmpty();
      if (onInput) onInput(serialize());
    };
    const saveSelection = () => {
      const sel = window.getSelection();
      if (!sel || !sel.rangeCount) return;
      const r = sel.getRangeAt(0);
      if (editor.contains(r.startContainer) && editor.contains(r.endContainer)) savedRange = r.cloneRange();
    };
    const currentRange = () => {
      const sel = window.getSelection();
      if (sel && sel.rangeCount) {
        const r = sel.getRangeAt(0);
        if (editor.contains(r.startContainer) && editor.contains(r.endContainer)) return r.cloneRange();
      }
      if (savedRange && editor.contains(savedRange.startContainer)) return savedRange.cloneRange();
      const end = document.createRange();
      end.selectNodeContents(editor);
      end.collapse(false);
      return end;
    };
    const setCaretAfter = (node) => {
      const sel = window.getSelection();
      if (!sel) return;
      sel.removeAllRanges();
      const r = document.createRange();
      if (node && node.parentNode) r.setStartAfter(node);
      else { r.selectNodeContents(editor); r.collapse(false); }
      r.collapse(true);
      sel.addRange(r);
      savedRange = r.cloneRange();
    };
    const insertText = (text) => {
      if (!text) return;
      const r = currentRange();
      r.deleteContents();
      const tn = document.createTextNode(String(text).replace(/\r\n/g, '\n'));
      r.insertNode(tn);
      editor.focus();
      setCaretAfter(tn);
      emit();
    };
    const insertParsedText = (text) => {
      const raw = String(text || '').replace(/\r\n/g, '\n');
      if (!raw) return;
      const r = currentRange();
      r.deleteContents();
      const frag = document.createDocumentFragment();
      appendParsed(frag, raw);
      const nodes = Array.from(frag.childNodes);
      r.insertNode(frag);
      editor.focus();
      if (nodes.length) setCaretAfter(nodes[nodes.length - 1]);
      emit();
    };
    const insertToken = (rawKey) => {
      const canonical = botTokenCanon(rawKey);
      if (!canonical) return;
      const r = currentRange();
      r.deleteContents();
      const span = tokenSpan(canonical);
      r.insertNode(span);
      const zw = document.createTextNode('\u200b');
      span.after(zw);
      editor.focus();
      setCaretAfter(zw);
      emit();
    };
    const removeAdjacentToken = (direction) => {
      const sel = window.getSelection();
      if (!sel || !sel.rangeCount) return false;
      const r = sel.getRangeAt(0);
      if (!r.collapsed || !editor.contains(r.startContainer)) return false;
      const sc = r.startContainer;
      const so = r.startOffset;
      let cand = null;
      if (sc.nodeType === Node.TEXT_NODE) {
        if (direction === 'back' && so === 0) {
          let sib = sc.previousSibling;
          while (sib && sib.nodeType === Node.TEXT_NODE && !(sib.nodeValue || '').replace(/\u200b/g, '')) sib = sib.previousSibling;
          if (sib && sib.nodeType === Node.ELEMENT_NODE && sib.classList.contains('bot-token')) cand = sib;
        } else if (direction === 'fwd' && so === (sc.nodeValue || '').length) {
          let sib = sc.nextSibling;
          while (sib && sib.nodeType === Node.TEXT_NODE && !(sib.nodeValue || '').replace(/\u200b/g, '')) sib = sib.nextSibling;
          if (sib && sib.nodeType === Node.ELEMENT_NODE && sib.classList.contains('bot-token')) cand = sib;
        }
      } else if (sc === editor) {
        const idx = direction === 'back' ? so - 1 : so;
        const sib = editor.childNodes[idx];
        if (sib && sib.nodeType === Node.ELEMENT_NODE && sib.classList.contains('bot-token')) cand = sib;
      }
      if (!cand) return false;
      const next = cand.nextSibling;
      if (next && next.nodeType === Node.TEXT_NODE && !(next.nodeValue || '').replace(/\u200b/g, '')) next.remove();
      const marker = document.createTextNode('\u200b');
      cand.replaceWith(marker);
      setCaretAfter(marker);
      emit();
      return true;
    };
    const setValue = (v) => {
      editor.replaceChildren();
      appendParsed(editor, v == null ? '' : String(v));
      syncEmpty();
      savedRange = null;
    };
    editor.addEventListener('keydown', (e) => {
      if (e.isComposing || composing) return;
      if (e.key === 'Enter') {
        e.preventDefault();
        insertText('\n');
      } else if (e.key === 'Backspace') {
        if (removeAdjacentToken('back')) e.preventDefault();
      } else if (e.key === 'Delete') {
        if (removeAdjacentToken('fwd')) e.preventDefault();
      }
    });
    editor.addEventListener('paste', (e) => {
      e.preventDefault();
      const text = ((e.clipboardData || window.clipboardData) && (e.clipboardData || window.clipboardData).getData('text/plain')) || '';
      if (text) insertParsedText(text);
    });
    editor.addEventListener('compositionstart', () => { composing = true; });
    editor.addEventListener('compositionend', () => { composing = false; saveSelection(); emit(); });
    editor.addEventListener('input', () => { if (composing) return; saveSelection(); emit(); });
    editor.addEventListener('keyup', saveSelection);
    editor.addEventListener('mouseup', saveSelection);
    editor.addEventListener('focus', saveSelection);
    editor.addEventListener('blur', () => { saveSelection(); if (onBlur) onBlur(serialize()); });
    editor.addEventListener('drop', (e) => e.preventDefault());
    setValue(value);
    const setVarValues = (values) => {
      if (!values) return;
      for (const [k, v] of Object.entries(values)) {
        varValues.set(botTokenCanon(k), String(v == null ? '' : v));
      }
      editor.querySelectorAll('.bot-token').forEach((span) => decorateToken(span));
    };
    return {
      wrap,
      el: editor,
      setValue,
      getValue: serialize,
      insertToken,
      setVarValues,
      focus: () => editor.focus(),
      setPlaceholder: (text) => editor.setAttribute('data-placeholder', text || ''),
    };
  };

  /** 底部变量栏：配置变量色块（有配置显示内容，无配置显示变量名） + ＋ 动态变量 弹出列表（定义名 + 说明）。 */
  const makeVarBar = (editor, templateKey) => {
    const dynVars = templateKey ? botDynamicVarsFor(templateKey) : [];
    let popOpen = false;
    let popEl = null;
    let trigger = null;
    const onDocClick = (e) => { if (popEl && !popEl.contains(e.target) && e.target !== trigger) closePop(); };
    const onDocEsc = (e) => { if (e.key === 'Escape') closePop(); };
    const closePop = () => {
      if (!popOpen) return;
      popOpen = false;
      if (popEl) popEl.hidden = true;
      if (trigger) trigger.setAttribute('aria-expanded', 'false');
      document.removeEventListener('click', onDocClick, true);
      document.removeEventListener('keydown', onDocEsc, true);
    };
    const openPop = () => {
      if (!popEl) return;
      popOpen = true;
      popEl.hidden = false;
      if (trigger) trigger.setAttribute('aria-expanded', 'true');
      setTimeout(() => {
        document.addEventListener('click', onDocClick, true);
        document.addEventListener('keydown', onDocEsc, true);
      }, 0);
    };
    const configChips = BOT_BRAND_VARS.map((v) => {
      const key = v.token.slice(1, -1);
      const value = botConfigValue(key).trim();
      const label = value || v.token;
      return h('button', {
        type: 'button', class: `bot-var-chip ${v.cls}`,
        title: `插入变量 {${key}}（${v.label}）${value ? ' · 当前内容：' + value : ' · 未配置，显示变量名'}`,
        text: label.length > 20 ? label.slice(0, 20) + '…' : label,
        onmousedown: (e) => e.preventDefault(),
        onclick: () => editor.insertToken(key),
      });
    });
    if (dynVars.length) {
      trigger = h('button', {
        type: 'button', class: 'bot-var-chip bot-dyn-trigger', text: '＋ 动态变量',
        title: '插入当前页面的动态变量（由实时数据填充，不可编辑）',
        'aria-haspopup': 'listbox', 'aria-expanded': 'false',
        onmousedown: (e) => e.preventDefault(),
        onclick: (e) => { e.stopPropagation(); if (popOpen) closePop(); else openPop(); },
      });
      popEl = h('div', { class: 'bot-dyn-pop', role: 'listbox', 'aria-label': '动态变量列表', hidden: true },
        dynVars.map((v) => h('button', {
          type: 'button', class: 'bot-dyn-item', role: 'option', title: v.description || '',
          onmousedown: (e) => e.preventDefault(),
          onclick: () => { editor.insertToken(v.key); closePop(); },
        },
          h('span', { class: 'bot-token var-dynamic bot-dyn-token', text: v.key }),
          h('span', { class: 'bot-dyn-desc', text: v.description || v.label || '' }))));
    }
    return h('div', { class: 'bot-var-bar' },
      h('div', { class: 'bot-var-chips' }, ...configChips, trigger),
      popEl);
  };

  const targetValueOf = (node) => {
    if (!node) return 'submenu';
    const p = node.payload && typeof node.payload === 'object' ? node.payload : {};
    switch (node.kind) {
      case 'builtin': return `builtin:${p.page || ''}`;
      case 'ranking_board': return `ranking_board:${p.board || ''}`;
      case 'action': return `action:${p.action || ''}`;
      case 'capability': return `capability:${p.capability || ''}`;
      case 'hot_keywords':
      case 'category_list':
      case 'ranking_index': return `special:${node.kind}`;
      case 'page': return 'page:help';
      default: return 'submenu';
    }
  };

  const setNodeTarget = (node, value, mode) => {
    const keepMode = mode === 'new_message' ? { mode: 'new_message' } : {};
    if (value === 'submenu') {
      node.kind = 'submenu';
      node.payload = { ...keepMode };
      return;
    }
    const idx = value.indexOf(':');
    const kind = idx < 0 ? value : value.slice(0, idx);
    const key = idx < 0 ? '' : value.slice(idx + 1);
    if (kind === 'capability') {
      const prevArgs = node.payload && node.payload.capability === key ? (node.payload.args || '') : '';
      node.kind = 'capability';
      node.payload = { capability: key, args: prevArgs, ...keepMode };
    } else if (kind === 'builtin') {
      node.kind = 'builtin';
      node.payload = { page: key, ...keepMode };
    } else if (kind === 'ranking_board') {
      node.kind = 'ranking_board';
      node.payload = { board: key, ...keepMode };
    } else if (kind === 'action') {
      node.kind = 'action';
      node.payload = { action: key, ...keepMode };
    } else if (kind === 'special') {
      node.kind = key;
      node.payload = { ...keepMode };
    } else if (kind === 'page') {
      node.kind = 'page';
      node.payload = { page: 'help', ...keepMode };
    } else {
      node.kind = 'submenu';
      node.payload = { ...keepMode };
    }
  };

  const targetOptionData = (node) => {
    const current = targetValueOf(node);
    const out = [];
    const addGroup = (group, items) => { for (const it of items) out.push({ ...it, group }); };
    addGroup('自定义', [
      { value: 'submenu', label: '💬 自定义子菜单（正文 + 子按钮）', desc: `自定义正文 + 子按钮（${node ? childrenOf(Number(node.id)).length : 0}）` },
    ]);
    const capGroups = new Map();
    for (const c of (BOT_SCHEMA.capabilities || [])) {
      if (!capGroups.has(c.group)) capGroups.set(c.group, []);
      capGroups.get(c.group).push(c);
    }
    for (const [groupName, list] of capGroups) {
      list.sort((a, b) => (a.status === b.status ? String(a.title).localeCompare(String(b.title)) : (a.status === 'ready' ? -1 : 1)));
      addGroup(`能力 · ${groupName}`, list.map((c) => ({
        value: `capability:${c.id}`,
        label: `${c.status === 'ready' ? '🟢' : '⚪'} ${c.title} · ${c.id}${c.status === 'planned' ? '（筹备中）' : ''}`,
        desc: `能力 · ${groupName} · ${c.status === 'ready' ? 'Ready' : 'Planned'} · a:${c.id}`,
      })));
    }
    const pageGroups = new Map();
    for (const p of (BOT_SCHEMA.builtin_pages || [])) {
      if (!pageGroups.has(p.group)) pageGroups.set(p.group, []);
      pageGroups.get(p.group).push(p);
    }
    for (const [groupName, list] of pageGroups) {
      addGroup(`内置页面 · ${groupName}`, list.map((p) => ({
        value: `builtin:${p.key}`,
        label: `📄 ${p.title} · ${p.key}`,
        desc: `内置页面 · ${groupName}${p.description ? ' · ' + p.description : ''}`,
      })));
    }
    addGroup('榜单', (BOT_SCHEMA.boards || []).map((b) => ({
      value: `ranking_board:${b.key}`, label: `🏆 ${b.title} · ${b.key}`, desc: `指定榜单 · ${b.key} · 实时快照`,
    })));
    addGroup('快捷动作', (BOT_SCHEMA.actions || []).map((a) => ({
      value: `action:${a.id}`, label: `⚡ ${a.title} · ${a.id}`, desc: `快捷动作 · ${a.description || a.id}`,
    })));
    addGroup('内置特殊页', (BOT_SCHEMA.special_kinds || []).map((sp) => ({
      value: `special:${sp.kind}`, label: `🧩 ${sp.title}`, desc: sp.description || '内置特殊页',
    })));
    if (node && node.kind === 'page') {
      addGroup('兼容', [{ value: 'page:help', label: '旧版帮助页 · page', desc: '旧版帮助页 · 迁移兼容' }]);
    }
    const known = new Set(out.map((o) => o.value));
    if (current && !known.has(current)) {
      addGroup('当前值', [{ value: current, label: `⚠️ ${current}`, desc: '未识别的目标值' }]);
    }
    return out;
  };

  /** 可搜索下拉：触发器 + 搜索框 + 分组筛选列表（动作目标过多，展开后必须可搜索）。 */
  const createSearchableSelect = ({ options, value, onChange, ariaLabel = '选择', placeholder = '搜索…' }) => {
    let opts = (options || []).slice();
    let cur = value;
    const valueEl = h('span', { class: 'bot-ss-value' });
    const caret = h('span', { class: 'bot-ss-caret', text: '▾' });
    const btn = h('button', {
      type: 'button', class: 'bot-ss-trigger', 'aria-label': ariaLabel,
      'aria-haspopup': 'listbox', 'aria-expanded': 'false',
    }, valueEl, caret);
    const search = h('input', {
      type: 'text', class: 'bot-ss-search', placeholder, 'aria-label': `${ariaLabel}搜索`, autocomplete: 'off',
    });
    const list = h('div', { class: 'bot-ss-list', role: 'listbox', 'aria-label': ariaLabel });
    const pop = h('div', { class: 'bot-ss-pop', hidden: true }, search, list);
    const el = h('div', { class: 'bot-ss' }, btn, pop);
    const syncLabel = () => {
      const hit = opts.find((o) => o.value === cur);
      valueEl.replaceChildren();
      if (!hit) {
        valueEl.append(h('span', { class: 'bot-ss-label', text: cur || '请选择' }));
        btn.title = '';
        return;
      }
      valueEl.append(h('span', { class: 'bot-ss-label', text: hit.label }));
      if (hit.desc) valueEl.append(h('span', { class: 'bot-ss-desc', text: hit.desc }));
      btn.title = [hit.group, hit.label, hit.desc].filter(Boolean).join(' · ');
    };
    const renderList = () => {
      const q = search.value.trim().toLowerCase();
      const shown = q
        ? opts.filter((o) => `${o.label} ${o.value} ${o.group}`.toLowerCase().includes(q))
        : opts;
      list.replaceChildren();
      if (!shown.length) {
        list.append(h('div', { class: 'bot-ss-empty', text: '没有匹配项' }));
        return;
      }
      let lastGroup = null;
      for (const o of shown) {
        if (o.group !== lastGroup) {
          lastGroup = o.group;
          list.append(h('div', { class: 'bot-ss-group', text: o.group }));
        }
        list.append(h('button', {
          type: 'button', class: `bot-ss-option${o.value === cur ? ' is-selected' : ''}`, role: 'option', dataset: { value: o.value },
          title: o.desc ? `${o.label} · ${o.desc}` : o.label,
          text: o.label,
          onclick: () => {
            cur = o.value;
            syncLabel();
            close();
            if (onChange) onChange(cur);
          },
        }));
      }
    };
    const close = () => {
      if (pop.hidden) return;
      pop.hidden = true;
      btn.setAttribute('aria-expanded', 'false');
      document.removeEventListener('click', onDocClick, true);
    };
    const onDocClick = (e) => { if (!el.contains(e.target)) close(); };
    const open = () => {
      if (!pop.hidden) return;
      const r = btn.getBoundingClientRect();
      const width = Math.max(r.width, 300);
      const spaceBelow = window.innerHeight - r.bottom - 14;
      const maxH = Math.max(150, Math.min(360, spaceBelow));
      pop.style.left = `${Math.min(window.innerWidth - width - 8, Math.max(8, r.left))}px`;
      pop.style.top = `${r.bottom + 4}px`;
      pop.style.width = `${width}px`;
      pop.style.maxHeight = `${maxH}px`;
      pop.hidden = false;
      btn.setAttribute('aria-expanded', 'true');
      search.value = '';
      renderList();
      setTimeout(() => { try { search.focus(); } catch (_) { /* ignore */ } }, 0);
      setTimeout(() => document.addEventListener('click', onDocClick, true), 0);
    };
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      if (pop.hidden) open(); else close();
    });
    search.addEventListener('input', () => { renderList(); });
    search.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') { e.preventDefault(); close(); btn.focus(); }
      else if (e.key === 'Enter') {
        e.preventDefault();
        const first = list.querySelector('.bot-ss-option');
        if (first) first.click();
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        const first = list.querySelector('.bot-ss-option');
        if (first) first.focus();
      }
    });
    list.addEventListener('keydown', (e) => {
      const items = Array.from(list.querySelectorAll('.bot-ss-option'));
      const idx = items.indexOf(document.activeElement);
      if (e.key === 'ArrowDown') { e.preventDefault(); if (items[idx + 1]) items[idx + 1].focus(); }
      else if (e.key === 'ArrowUp') { e.preventDefault(); if (idx > 0) items[idx - 1].focus(); else search.focus(); }
      else if (e.key === 'Escape') { e.preventDefault(); close(); btn.focus(); }
    });
    syncLabel();
    return {
      el,
      close,
      getValue: () => cur,
      setValue: (v) => { cur = v; syncLabel(); },
      setOptions: (next) => { opts = (next || []).slice(); syncLabel(); if (!pop.hidden) renderList(); },
    };
  };
  const paintInspector = () => {
    const view = resolveView();
    let bodyDirty = false;
    let bodySeq = 0;
    if (profileOpen) {
      const data = profileData || {};
      const limits = data.limits || { name: 64, short_description: 120, description: 512 };
      const defaults = data.defaults || {};
      const statusEl = h('span', { class: `menu-autosave ${saveState.tone}`.trim(), text: saveState.text });
      saveStatusEl = statusEl;
      const nameCount = h('span', { class: 'bot-char-count', text: `${String(profileForm.name || '').length}/${limits.name}` });
      const nameInput = h('input', {
        type: 'text', value: botMenuLocalizeTokens(profileForm.name || ''), maxlength: limits.name,
        placeholder: defaults.name ? botMenuLocalizeTokens(defaults.name) : '{英文}{品牌}', 'aria-label': 'Bot 名称',
      });
      nameInput.addEventListener('input', () => {
        profileForm.name = nameInput.value;
        nameCount.textContent = `${nameInput.value.length}/${limits.name}`;
        paintPhone();
        scheduleBotProfileSave();
      });
      const shortEditor = makeTokenEditor({
        value: botMenuLocalizeTokens(profileForm.short_description || ''),
        ariaLabel: '简介',
        placeholder: defaults.short_description ? botMenuLocalizeTokens(defaults.short_description) : 'Bot 资料页简介',
        onInput: (value) => {
          profileForm.short_description = value;
          shortCount.textContent = `${value.length}/${limits.short_description}`;
          paintPhone();
          scheduleBotProfileSave();
        },
      });
      const shortCount = h('span', { class: 'bot-char-count', text: `${String(profileForm.short_description || '').length}/${limits.short_description}` });
      const descEditor = makeTokenEditor({
        value: botMenuLocalizeTokens(profileForm.description || ''),
        ariaLabel: '描述',
        placeholder: defaults.description ? botMenuLocalizeTokens(defaults.description) : '首次打开聊天时的说明',
        onInput: (value) => {
          profileForm.description = value;
          descCount.textContent = `${value.length}/${limits.description}`;
          paintPhone();
          scheduleBotProfileSave();
        },
      });
      const descCount = h('span', { class: 'bot-char-count', text: `${String(profileForm.description || '').length}/${limits.description}` });
      const resetField = (key, editor, count, limit) => {
        const v = botMenuLocalizeTokens(defaults[key] || '');
        profileForm[key] = v;
        editor.setValue(v);
        count.textContent = `${v.length}/${limit}`;
        paintPhone();
        scheduleBotProfileSave();
      };
      const shortReset = h('button', { type: 'button', class: 'bot-link-btn', text: '恢复默认', onclick: () => resetField('short_description', shortEditor, shortCount, limits.short_description) });
      const descReset = h('button', { type: 'button', class: 'bot-link-btn', text: '恢复默认', onclick: () => resetField('description', descEditor, descCount, limits.description) });
      inspectorMount.replaceChildren(h('div', { class: 'bot-inspector-card' },
        h('div', { class: 'bot-inspector-head' },
          h('div', { class: 'bot-inspector-title-wrap' },
            h('div', { class: 'bot-inspector-kicker', text: 'Bot 资料 · setMyName / setMyShortDescription / setMyDescription' }),
            h('h3', { text: '资料页' })),
          statusEl),
        h('div', { class: 'bot-inspector-scroll' },
          h('div', { class: 'bot-inspector-section' },
            h('label', { class: 'field' },
              h('div', { class: 'bot-field-head' },
                h('span', { class: 'bot-field-label' }, 'Bot 名称', helpDot('Bot API setMyName（0–64 字符）：Bot 资料页与聊天标题显示的名称，支持 {品牌} {英文} 变量。头像、@username、主 Mini App（打开应用）只能由 @BotFather 修改。')),
                nameCount),
              nameInput)),
          h('div', { class: 'bot-inspector-section' },
            h('div', { class: 'bot-body-head' },
              sectionTitle('简介', 'Bot API setMyShortDescription（0–120 字符）：显示在 Bot 资料页的简介区域，支持品牌变量，点击下方色块插入。'),
              shortCount, shortReset),
            shortEditor.wrap, makeVarBar(shortEditor, '')),
          h('div', { class: 'bot-inspector-section is-grow' },
            h('div', { class: 'bot-body-head' },
              sectionTitle('描述', 'Bot API setMyDescription（0–512 字符）：用户首次打开与 Bot 的私聊时显示，支持品牌变量，点击下方色块插入。'),
              descCount, descReset),
            descEditor.wrap, makeVarBar(descEditor, '')))));
      return;
    }
    if (botMenuDesigner.menuButton) {
      const statusEl = h('span', { class: `menu-autosave ${saveState.tone}`.trim(), text: saveState.text });
      saveStatusEl = statusEl;
      const headerTitle = h('h3', { text: botMenuButtonLabel() || '左下角按钮' });
      const titleInput = h('input', {
        type: 'text', value: botMenuLocalizeTokens(currentMenuButtonTemplate()), maxlength: 64,
        placeholder: '{英文}发现', 'aria-label': '按钮标题',
      });
      const syncChip = () => {
        headerTitle.textContent = botMenuButtonLabel() || '左下角按钮';
        const chip = phoneMount.querySelector('.phone-bot-chip');
        if (chip) {
          chip.textContent = botMenuButtonLabel();
          chip.setAttribute('aria-label', `左下角按钮 ${botMenuButtonLabel()}`);
        }
      };
      titleInput.addEventListener('input', () => {
        scheduleMenuButtonSave(titleInput.value);
        syncChip();
      });
      const resetBtn = button('恢复默认', () => {
        const d = '{英文}发现';
        titleInput.value = d;
        scheduleMenuButtonSave(d);
        syncChip();
      }, 'btn btn-sm');
      inspectorMount.replaceChildren(h('div', { class: 'bot-inspector-card' },
        h('div', { class: 'bot-inspector-head' },
          h('div', { class: 'bot-inspector-title-wrap' },
            h('div', { class: 'bot-inspector-kicker', text: 'BotMenuButton · setChatMenuButton' }),
            headerTitle),
          statusEl),
        h('div', { class: 'bot-inspector-scroll' },
          h('div', { class: 'bot-inspector-section' },
            h('label', { class: 'field' },
              h('span', { class: 'bot-field-label' }, '按钮标题', helpDot('输入框左侧蓝色按钮的文案，支持 emoji 与品牌变量 {品牌} {英文} {频道} {备用}；对应 Telegram BotMenuButton（setChatMenuButton）的 text，保存到品牌配置 brand_menu_button。')),
              titleInput),
            h('div', { class: 'bot-target-row' },
              h('div', { class: 'field' },
                h('span', { class: 'bot-field-label' }, '点击后', helpDot('BotMenuButton 固定为 WebApp / MiniApp 类型：点击直接打开站内 MiniApp 入口 /feed；对应 Bot API setChatMenuButton（配置 HTTPS 公网地址后由后端下发）。')),
                h('div', { class: 'bot-target-meta' },
                  h('div', { class: 'bot-target-meta-head' },
                    h('b', { text: '📱 打开 MiniApp' }),
                    h('code', { class: 'bot-target-id', text: '/feed' }),
                    h('span', { class: 'muted', text: 'setChatMenuButton' }))))),
            h('div', { class: 'bot-profile-actions' }, resetBtn)))));
      return;
    }
    const sel = view.selected;
    if (!sel) {
      saveStatusEl = null;
      const defaultRootTpl = (BOT_SCHEMA.body_templates && BOT_SCHEMA.body_templates.root) || '';
      const defaultHintTpl = (BOT_SCHEMA.body_templates && BOT_SCHEMA.body_templates.start_hint) || '';
      const effectiveRootTpl = rootText.trim() ? rootText : defaultRootTpl;
      const effectiveHintTpl = rootHintText.trim() ? rootHintText : defaultHintTpl;
      let rootEditor;
      let hintEditor;
      const rootResetBtn = h('button', {
        type: 'button', class: 'bot-link-btn', text: '恢复默认',
        onclick: () => {
          rootEditor.setValue(botMenuLocalizeTokens(defaultRootTpl));
          scheduleRootSave('', rootHintText);
        },
      });
      rootEditor = makeTokenEditor({
        value: botMenuLocalizeTokens(effectiveRootTpl),
        ariaLabel: '根欢迎语',
        placeholder: '编辑 /start 欢迎语文案，或插入品牌变量…',
        onInput: (value) => {
          scheduleRootSave(value, rootHintText);
          paintPhone();
        },
        onBlur: () => {
          if (!rootEditor.getValue().trim() && defaultRootTpl) {
            rootEditor.setValue(botMenuLocalizeTokens(defaultRootTpl));
            paintPhone();
          }
        },
      });
      const hintResetBtn = h('button', {
        type: 'button', class: 'bot-link-btn', text: '恢复默认',
        onclick: () => {
          hintEditor.setValue(botMenuLocalizeTokens(defaultHintTpl));
          scheduleRootSave(rootText, '');
          paintPhone();
        },
      });
      hintEditor = makeTokenEditor({
        value: botMenuLocalizeTokens(effectiveHintTpl),
        ariaLabel: '输入框提示消息',
        placeholder: '第二条消息提示文案…',
        onInput: (value) => {
          scheduleRootSave(rootText, value);
          paintPhone();
        },
        onBlur: () => {
          if (!hintEditor.getValue().trim() && defaultHintTpl) {
            hintEditor.setValue(botMenuLocalizeTokens(defaultHintTpl));
            paintPhone();
          }
        },
      });
      hintEditor.el.classList.add('is-compact');
      const searchInput = h('input', { type: 'search', placeholder: '文案或 ID', 'aria-label': '快速定位按钮' });
      const resultsEl = h('div', { class: 'bot-quick-results' });
      const jumpTo = (node) => {
        simPreview = null;
        simBackStack = [];
        if (nodeHasPage(node)) { openNode(node); return; }
        const anc = ancestorsOf(node).slice(0, -1);
        botMenuDesigner.path = anc.map((n) => Number(n.id));
        botMenuDesigner.selected = Number(node.id);
        paintAll();
      };
      searchInput.addEventListener('input', () => {
        const q = searchInput.value.trim().toLowerCase();
        resultsEl.replaceChildren();
        if (!q) return;
        const hits = all.filter((n) => String(n.label || '').toLowerCase().includes(q) || String(n.icon || '').toLowerCase().includes(q) || String(n.id) === q).slice(0, 8);
        if (!hits.length) { resultsEl.append(h('div', { class: 'muted', text: '没有匹配的按钮' })); return; }
        for (const n of hits) {
          resultsEl.append(h('button', {
            type: 'button', class: 'bot-jump-item',
            text: `${botMenuLabel(n)} · #${n.id}`,
            onclick: () => jumpTo(n),
          }));
        }
      });
      inspectorMount.replaceChildren(h('div', { class: 'bot-inspector-card' },
        h('div', { class: 'bot-inspector-head' },
          h('div', { class: 'bot-inspector-title-wrap' },
            h('div', { class: 'bot-inspector-kicker', text: '页面设置' }),
            h('h3', { text: rootText.trim() ? '根菜单（自定义欢迎语）' : '根菜单' }))),
        h('div', { class: 'bot-inspector-scroll' },
          h('div', { class: 'bot-inspector-section is-grow' },
            h('div', { class: 'bot-body-head' },
              sectionTitle('第一条消息 · 根欢迎语', '触发 /start 时发送的第一条消息；支持 Telegram HTML；文字可自由编辑，品牌变量以彩色 token 嵌入（点击下方色块插入）；清空恢复内置欢迎语。'),
              rootResetBtn),
            rootEditor.wrap,
            makeVarBar(rootEditor, 'root')),
          h('div', { class: 'bot-inspector-section' },
            h('div', { class: 'bot-body-head' },
              sectionTitle('第二条消息 · 输入框提示', '紧随其后的第二条消息，携带 ReplyKeyboardMarkup（🏠 首页 / 🧭 发现 / 👤 我的）；清空恢复内置提示。'),
              hintResetBtn),
            hintEditor.wrap,
            makeVarBar(hintEditor, 'start_hint')),
          h('div', { class: 'bot-inspector-section bot-quick-section' },
            h('label', { class: 'field' },
              h('span', { class: 'bot-field-label' }, '快速定位按钮'),
              searchInput),
            resultsEl))));
      return;
    }

    const ancestors = ancestorsOf(sel);
    const pathText = ['/start', ...ancestors.map((n) => botMenuLabel(n))].join(' › ');
    const headerTitle = h('h3', { text: botMenuLabel(sel) || '（未命名）' });
    const kickerEl = h('div', { class: 'bot-inspector-kicker', text: `${botMenuKindLabel(sel.kind)} · #${sel.id}` });
    const statusEl = h('span', { class: `menu-autosave ${saveState.tone}`.trim(), text: saveState.text });
    saveStatusEl = statusEl;

    const refresh = (delay = 0) => {
      headerTitle.textContent = botMenuLabel(sel) || '（未命名）';
      kickerEl.textContent = `${botMenuKindLabel(sel.kind)} · #${sel.id}`;
      paintPhone();
      scheduleSave(sel.id, delay);
    };

    // ---- 1. 按钮标题：emoji + 文案共用一个输入框 ----
    const titleInput = h('input', {
      type: 'text', value: botMenuLabel(sel), maxlength: 48, placeholder: '🔹 按钮文案', 'aria-label': '按钮标题',
    });
    const syncTitle = (delay = 450) => {
      const parsed = parseBotMenuTitle(titleInput.value);
      sel.icon = parsed.icon;
      sel.label = parsed.label;
      headerTitle.textContent = botMenuLabel(sel) || '（未命名）';
      const el = phoneMount.querySelector(`.phone-kb-btn[data-id="${Number(sel.id)}"] .kb-label`);
      if (el) el.textContent = botMenuLabel(sel) || '（未命名）';
      scheduleSave(sel.id, delay);
    };
    titleInput.addEventListener('input', () => syncTitle());
    titleInput.addEventListener('change', () => syncTitle(0));

    // ---- 2. 点击后：触发方式与标题同行；动作目标独占一行且可搜索 ----
    const modeSel = h('select', { 'aria-label': '点击后行为' },
      (BOT_SCHEMA.click_modes || []).map((m) => h('option', {
        value: m.id, selected: botMenuModeOf(sel) === m.id, text: m.title,
      })));
    const targetSelect = createSearchableSelect({
      options: targetOptionData(sel),
      value: targetValueOf(sel),
      ariaLabel: '动作目标',
      placeholder: '搜索能力 / 页面 / 榜单 / 动作…',
      onChange: (value) => {
        setNodeTarget(sel, value, modeSel.value);
        renderTargetExtras();
        syncBodyField();
        refresh(0);
      },
    });
    const targetField = h('div', { class: 'field bot-target-row' },
      h('span', { class: 'bot-field-label' }, '动作目标', helpDot('输入关键词可即时筛选：能力（统一能力目录，按需填参数）、内置页面、指定榜单、快捷动作、内置特殊页或自定义子菜单。')),
      targetSelect.el);
    const targetExtras = h('div', { class: 'bot-target-extras' });

    // ---- 3. 页面正文：Token 模板（可编辑文案 + 不可编辑变量） ----
    const bodyKinds = ['submenu', 'builtin', 'hot_keywords', 'category_list', 'ranking_index', 'ranking_board', 'page'];
    const bodyTplKey = templateKeyForNode(sel);
    const defaultBodyTpl = (BOT_SCHEMA.body_templates && BOT_SCHEMA.body_templates[bodyTplKey]) || '';
    const bodySourceHint = h('span', { class: 'bot-body-source' });
    const bodyResetBtn = h('button', { type: 'button', class: 'bot-link-btn', text: '恢复内置', hidden: true });
    let bodyEditor;
    const refreshBodySource = () => {
      const custom = !!(sel.body_text && sel.body_text.trim());
      bodySourceHint.textContent = custom ? '已自定义模板' : '当前使用内置模板';
      bodyResetBtn.hidden = !custom;
    };
    bodyEditor = makeTokenEditor({
      value: botMenuLocalizeTokens(sel.body_text && sel.body_text.trim() ? sel.body_text : defaultBodyTpl),
      ariaLabel: '页面正文',
      placeholder: '编辑正文文案或插入变量…',
      onInput: (value) => {
        bodyDirty = true;
        sel.body_text = value;
        refreshBodySource();
        scheduleSave(sel.id, 500);
      },
      onBlur: () => {
        if (!sel.body_text || !sel.body_text.trim()) {
          bodyEditor.setValue(botMenuLocalizeTokens(defaultBodyTpl));
          refreshBodySource();
        }
      },
    });
    bodyResetBtn.addEventListener('click', () => {
      bodyDirty = false;
      sel.body_text = '';
      bodyEditor.setValue(botMenuLocalizeTokens(defaultBodyTpl));
      refreshBodySource();
      scheduleSave(sel.id, 0);
    });
    if (bodyTplKey && botDynamicVarsFor(bodyTplKey).length) {
      api(`/api/admin/menu-preview${previewParams({ node_id: Number(sel.id) })}`).then((p) => {
        if (!p || !Array.isArray(p.body_vars)) return;
        if (Number(botMenuDesigner.selected) !== Number(sel.id)) return;
        const vals = {};
        for (const v of p.body_vars) vals[v.key] = v.value || '';
        bodyEditor.setVarValues(vals);
      }).catch(() => {});
    }
    const bodyField = h('div', { class: 'bot-inspector-section is-grow' },
      h('div', { class: 'bot-body-head' },
        sectionTitle('页面正文', '正文由可编辑文案 + 不可编辑变量 token 组成：配置变量来自系统设置，动态变量由页面实时数据填充；直接编辑文字或插入变量；清空恢复内置模板。'),
        bodySourceHint, bodyResetBtn),
      bodyEditor.wrap,
      makeVarBar(bodyEditor, bodyTplKey));
    const syncBodyField = () => {
      const show = bodyKinds.includes(sel.kind);
      bodyField.hidden = !show;
      if (!show) return;
      bodyEditor.setPlaceholder(sel.kind === 'submenu'
        ? '自定义菜单正文（支持 HTML 与变量）'
        : '编辑页面文案或插入变量；清空恢复内置模板');
      refreshBodySource();
    };
    const renderTargetExtras = () => {
      targetExtras.replaceChildren();
      targetSelect.close();
      const isUrl = modeSel.value === 'url';
      targetField.hidden = isUrl;
      if (isUrl) {
        const kindSel = h('select', { 'aria-label': '链接类型' }, [
          h('option', { value: 'url', selected: sel.kind !== 'webapp', text: '🔗 外链' }),
          h('option', { value: 'webapp', selected: sel.kind === 'webapp', text: '📱 MiniApp' }),
        ]);
        const urlInput = h('input', { type: 'text', value: (sel.payload && sel.payload.url) || '', placeholder: 'https://...', 'aria-label': '目标链接' });
        kindSel.addEventListener('change', () => {
          sel.kind = kindSel.value;
          sel.payload = { ...(sel.payload || {}), url: urlInput.value.trim() };
          refresh(0);
        });
        const syncUrl = (delay) => {
          sel.kind = kindSel.value;
          sel.payload = { ...(sel.payload || {}), url: urlInput.value.trim() };
          refresh(delay);
        };
        urlInput.addEventListener('input', () => syncUrl(450));
        urlInput.addEventListener('change', () => syncUrl(0));
        targetExtras.append(h('div', { class: 'bot-inspector-grid bot-compact-grid' },
          h('label', { class: 'field' }, h('span', { class: 'bot-field-label' }, '链接类型'), kindSel),
          h('label', { class: 'field' }, h('span', { class: 'bot-field-label' }, '目标链接', helpDot('必须以 https:// 开头；点击按钮由 Telegram 直接打开。WebApp 为站内 MiniApp 打开方式。')), urlInput)));
        return;
      }
      const value = targetSelect.getValue();
      const idx = value.indexOf(':');
      const kind = idx < 0 ? value : value.slice(0, idx);
      const key = idx < 0 ? '' : value.slice(idx + 1);
      if (kind === 'capability') {
        const cap = botMenuCapability(key);
        const argSpec = cap && cap.args;
        if (argSpec && argSpec.kind === 'select') {
          const argSel = h('select', { 'aria-label': '能力参数' });
          argSel.append(h('option', { value: '', selected: !(sel.payload && sel.payload.args), text: '默认' }));
          for (const opt of (argSpec.options || [])) {
            argSel.append(h('option', { value: opt.value, selected: (sel.payload && sel.payload.args) === opt.value, text: `${opt.label} · ${opt.value}` }));
          }
          argSel.addEventListener('change', () => {
            sel.payload = { ...(sel.payload || {}), capability: key, args: argSel.value };
            refresh(0);
            renderTargetExtras();
          });
          targetExtras.append(h('label', { class: 'field' }, h('span', { class: 'bot-field-label' }, '能力参数'), argSel));
        } else if (argSpec && argSpec.kind === 'text') {
          const argInput = h('input', { type: 'text', value: (sel.payload && sel.payload.args) || '', placeholder: argSpec.placeholder || '', 'aria-label': '能力参数' });
          argInput.addEventListener('input', () => {
            sel.payload = { ...(sel.payload || {}), capability: key, args: argInput.value.trim() };
            refresh(450);
          });
          argInput.addEventListener('change', () => {
            sel.payload = { ...(sel.payload || {}), capability: key, args: argInput.value.trim() };
            refresh(0);
          });
          targetExtras.append(h('label', { class: 'field' }, h('span', { class: 'bot-field-label' }, '能力参数'), argInput));
        }
      } else if (kind === 'builtin') {
        const spec = botMenuPageSpec(key);
        if (spec && spec.admin_route) {
          targetExtras.append(h('div', { class: 'bot-target-links' },
            h('a', { class: 'bot-link-btn', href: spec.admin_route, text: '前往配置 →' })));
        }
      }
    };

    modeSel.addEventListener('change', () => {
      const mode = modeSel.value;
      if (mode === 'url') {
        sel.kind = 'url';
        sel.payload = { url: (sel.payload && sel.payload.url) || '' };
      } else if (sel.kind === 'url' || sel.kind === 'webapp') {
        sel.kind = 'submenu';
        sel.payload = mode === 'new_message' ? { mode: 'new_message' } : {};
        targetSelect.setValue('submenu');
      } else {
        const p = { ...(sel.payload || {}) };
        if (mode === 'new_message') p.mode = 'new_message'; else delete p.mode;
        sel.payload = p;
      }
      renderTargetExtras();
      syncBodyField();
      refresh(0);
    });
    inspectorMount.replaceChildren(h('div', { class: 'bot-inspector-card' },
      h('div', { class: 'bot-inspector-head' },
        h('div', { class: 'bot-inspector-title-wrap' }, kickerEl, headerTitle, h('p', { class: 'bot-inspector-path', text: pathText })),
        statusEl),
      h('div', { class: 'bot-inspector-scroll' },
        h('div', { class: 'bot-inspector-section bot-click-section' },
          h('div', { class: 'bot-title-mode-row' },
            h('label', { class: 'field' },
              h('span', { class: 'bot-field-label' }, '按钮标题', helpDot('图标就是 emoji，与文案在同一个输入框（例：🔹 新按钮）；自动拆分为图标 + 文案。')),
              titleInput),
            h('label', { class: 'field' },
              h('span', { class: 'bot-field-label' }, '触发方式', helpDot('内联变化：编辑当前消息；下条打开：发送新消息；打开链接：URL / MiniApp。')),
              modeSel)),
          targetField,
          targetExtras),
        bodyField)));

    renderTargetExtras();
    syncBodyField();
  };
  let ctxMenu = null;
  const closeCtxMenu = () => {
    if (ctxMenu) { ctxMenu.remove(); ctxMenu = null; }
    document.removeEventListener('click', closeCtxMenu, true);
    document.removeEventListener('keydown', ctxEsc, true);
  };
  const ctxEsc = (e) => { if (e.key === 'Escape') closeCtxMenu(); };
  const showContextMenu = (x, y, items) => {
    closeCtxMenu();
    ctxMenu = h('div', { class: 'phone-ctx-menu', role: 'menu' },
      items.map((it) => h('button', {
        type: 'button',
        role: 'menuitem',
        class: `phone-ctx-item${it.danger ? ' danger' : ''}`,
        text: it.label,
        onclick: (e) => { e.stopPropagation(); closeCtxMenu(); try { it.run(); } catch (err) { toast(errorMessage(err), 'error'); } },
      })));
    document.body.append(ctxMenu);
    const rect = ctxMenu.getBoundingClientRect();
    ctxMenu.style.left = `${Math.min(window.innerWidth - rect.width - 8, Math.max(8, x))}px`;
    ctxMenu.style.top = `${Math.min(window.innerHeight - rect.height - 8, Math.max(8, y))}px`;
    setTimeout(() => {
      document.addEventListener('click', closeCtxMenu, true);
      document.addEventListener('keydown', ctxEsc, true);
    }, 0);
  };

  const paintAll = () => {
    resolveView();
    paintCrumbs();
    paintPhone();
    paintInspector();
    loadPreview();
  };

  paintAll();

  const designer = h('div', { class: 'bot-designer' },
    h('section', { class: 'phone-stage' }, phoneMount),
    inspectorMount);

  const stack = h('div', { class: 'stack' }, designer);
  return { body: stack, actions: [] };
}


const NAV_COLLAPSE_KEY = 'sousou.admin.nav.collapsed';
const navDesktop = window.matchMedia('(min-width: 860px)');
const navState = {
  open: new Set(),
  collapsed: (() => {
    try { return localStorage.getItem(NAV_COLLAPSE_KEY) === '1'; } catch { return false; }
  })(),
};

function setNavCollapsed(collapsed) {
  navState.collapsed = collapsed;
  try { localStorage.setItem(NAV_COLLAPSE_KEY, collapsed ? '1' : '0'); } catch { /* private mode */ }
  syncShellCollapse();
}

function syncShellCollapse() {
  const on = navState.collapsed && navDesktop.matches;
  const shell = $('.shell');
  if (shell) shell.classList.toggle('is-nav-collapsed', on);
  const btn = $('.sidebar-collapse');
  if (!btn) return;
  btn.textContent = on ? '›' : '‹';
  const label = on ? '展开导航' : '收起导航';
  btn.title = label;
  btn.setAttribute('aria-label', label);
}

navDesktop.addEventListener('change', syncShellCollapse);

function setNavGroupOpen(groupId, open) {
  navState.open.clear();
  if (open && groupId) navState.open.add(groupId);
  for (const children of document.querySelectorAll('[data-nav-children]')) {
    const id = children.dataset.navChildren;
    const isOpen = navState.open.has(id);
    children.hidden = !isOpen;
    const header = document.querySelector(`[data-nav-toggle="${id}"]`);
    if (header) header.setAttribute('aria-expanded', String(isOpen));
  }
}

function syncNavGroup(sectionId) {
  const group = NAV_GROUPS.find((g) => g.sections.includes(sectionId));
  if (group) setNavGroupOpen(group.id, true);
}

function renderShell() {
  const nav = h('nav', { class: 'nav', 'aria-label': '后台导航' });
  for (const group of NAV_GROUPS) {
    const sections = group.sections
      .map((id) => SECTIONS.find((sec) => sec.id === id))
      .filter((sec) => sec && !sec.hidden);
    if (!sections.length) continue;
    if (group.direct) {
      const sec = sections[0];
      nav.append(h('a', {
        href: `#${sec.id}`, dataset: { section: sec.id }, class: 'nav-top', title: group.label,
      },
        h('span', { class: 'nav-group-icon', 'aria-hidden': 'true' }, navIcon(group.icon)),
        h('span', { class: 'nav-group-label', text: group.label })));
      continue;
    }
    const open = navState.open.has(group.id);
    const children = h('div', {
      class: 'nav-children', id: `nav-children-${group.id}`,
      dataset: { navChildren: group.id }, hidden: !open,
    }, sections.map((sec) => h('a', {
      href: `#${sec.id}`, dataset: { section: sec.id }, class: 'sub', title: sec.label,
    },
      h('span', { class: 'nav-link-label', text: sec.label }),
      sec.countKey ? h('span', { class: 'count', hidden: true, dataset: { count: sec.countKey } }) : null)));
    const chevron = h('span', { class: 'nav-group-chevron', 'aria-hidden': 'true' }, s('svg', { viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': 2, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }, s('path', { d: 'm9 6 6 6-6 6' })));
    const header = h('button', {
      type: 'button', class: 'nav-group-toggle', 'aria-expanded': String(open),
      'aria-controls': `nav-children-${group.id}`, dataset: { navToggle: group.id }, title: group.label,
    },
      h('span', { class: 'nav-group-icon', 'aria-hidden': 'true' }, navIcon(group.icon)),
      h('span', { class: 'nav-group-label', text: group.label }),
      chevron);
    header.addEventListener('click', () => {
      if (!navDesktop.matches) { location.hash = `#${sections[0].id}`; return; }
      if (navState.collapsed) { setNavCollapsed(false); setNavGroupOpen(group.id, true); return; }
      setNavGroupOpen(group.id, !navState.open.has(group.id));
    });
    nav.append(h('div', { class: 'nav-group' }, header, children));
  }

  const collapse = h('button', {
    type: 'button', class: 'sidebar-collapse', title: '收起导航', 'aria-label': '收起导航', text: '‹',
  });
  collapse.addEventListener('click', () => setNavCollapsed(!navState.collapsed));

  const brand = h('div', { class: 'brand' },
    h('span', { class: 'brand-mark', 'aria-hidden': 'true' }, navIcon('search')),
    h('div', { class: 'brand-text' }, h('b', { text: brandState.name }), h('span', { text: '运营后台' })),
    h('span', { class: 'brand-version', text: 'v0.1' }),
    collapse);

  const sidebar = h('aside', { class: 'sidebar' },
    brand,
    nav,
    h('div', { class: 'sidebar-foot' },
      h('a', { class: 'sidebar-tool', href: '/feed', target: '_blank', rel: 'noopener' },
        navIcon('external'), h('span', { text: 'MiniApp' })),
      h('div', { class: 'sidebar-user' },
        h('span', { class: 'avatar', 'aria-hidden': 'true', text: '管' }),
        h('span', { class: 'user-meta' }, h('b', { text: '管理员' }), h('small', { text: '全站权限' })),
        h('button', {
          type: 'button', class: 'logout-btn', title: '退出登录', 'aria-label': '退出登录',
          onclick: () => { auth.clear(); renderLogin(); },
        }, navIcon('logout')))));

  $('#app').replaceChildren(h('div', { class: 'shell' }, sidebar, h('main', { class: 'main', id: 'main', tabindex: '-1' })));
  syncShellCollapse();
}

function renderLogin(message = '') {
  document.title = `${brandState.name}运营后台`;
  const input = h('input', { type: 'password', id: 'login-token', name: 'token', required: true, autocomplete: 'current-password' });
  const remember = h('input', { type: 'checkbox', id: 'login-remember', checked: true });
  const error = h('p', { class: 'error', role: 'alert', text: message });
  const submit = h('button', { type: 'submit', class: 'btn btn-primary', text: '进入后台' });
  const form = h('form', {
    onsubmit: async (e) => {
      e.preventDefault();
      error.textContent = '';
      submit.disabled = true;
      try {
        const token = input.value.trim();
        const res = await fetch('/api/admin/overview', { headers: { 'x-admin-token': token } });
        if (res.status === 401) { error.textContent = '口令不正确。'; return; }
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        auth.set(token, remember.checked);
        start();
      } catch (err) {
        error.textContent = `无法连接后台：${err.message}`;
      } finally {
        submit.disabled = false;
      }
    },
  },
  h('h1', { text: `${brandState.name}运营后台` }),
  h('label', { class: 'field', for: 'login-token' }, h('span', { text: '管理口令' }), input),
  h('label', { class: 'check', for: 'login-remember' }, remember, '在这台设备上记住'),
  error,
  submit);
  $('#app').replaceChildren(h('main', { class: 'login' }, form));
  input.focus();
}

let routerBound = false;
async function start() {
  try {
    const data = await api('/api/admin/brand');
    if (data?.brand) brandState = { ...brandState, ...data.brand };
  } catch { /* 品牌接口失败不阻塞后台启动 */ }
  renderShell();
  if (!routerBound) {
    window.addEventListener('hashchange', () => renderRoute({ focus: true }));
    setInterval(() => { if (document.visibilityState === 'visible' && auth.token && $('#main')) refreshCounts(); }, 60_000);
    routerBound = true;
  }
  renderRoute();
  refreshCounts();
}

if (auth.token) start();
else renderLogin();

