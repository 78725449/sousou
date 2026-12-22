// ???????????
import { $, afterMutation, api, button, dataTable, extLink, filterSelect, fmtTime, formDialog, h, hashFor, kv, money, refreshButton, s, switchEl, toast, toCents, uidLink } from '../core.js';

export let AD_SCHEMA = { kinds: [], statuses: [] };

export const AD_STATUS_TONE = {
  pending_payment: 'orange', pending_review: 'warn', dispatching: 'orange', delivery_issue: 'bad',
  active: 'good', completed: '', rejected: 'bad', refunded: '',
};

export const adKindMeta = (kind) => AD_SCHEMA.kinds.find((k) => k.value === kind) || {};

export const adKindLabel = (kind) => adKindMeta(kind).label || kind;

export const isExternalAdKind = (kind) => Boolean(adKindMeta(kind).external);

export const adOrderStatusLabel = (status) => (AD_SCHEMA.statuses.find((s) => s.value === status) || {}).label || status;

export const adOrderStatusBadge = (status) => h('span', {
  class: `badge ${AD_STATUS_TONE[status] || ''}`.trim(), text: adOrderStatusLabel(status),
});

export const quoteSourceLabel = (order) => {
  const source = order && order.quote_snapshot && typeof order.quote_snapshot === 'object'
    ? order.quote_snapshot.pricing_source : '';
  if (source === 'rank_price_ladder') return '名次配置';
  if (source === 'base_price') return '基础价';
  return '';
};

export function adKindOptions(includeAll = false) {
  const items = AD_SCHEMA.kinds.map((k) => [k.value, k.label]);
  return includeAll ? [['all', '全部类型']].concat(items) : items;
}

export function adOrderStatusOptions() {
  return [['all', '全部状态']].concat(AD_SCHEMA.statuses.map((s) => [s.value, s.label]));
}

export function parseRankPrices(value, kind) {
  if (kind !== 'keyword_rank') return [];
  const raw = String(value || '').trim();
  if (!raw) return [];
  return raw.split(/[\s,，]+/).filter(Boolean).map(toCents);
}

export async function saveAdSlot(slot, values) {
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

export async function renderAdSlots(params) {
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

export async function renderAdOrders(params) {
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
