// ????????????
import { afterMutation, api, button, channelCell, channelSelectOptions, CONTENT_KINDS, CONTENT_SOURCES, contentCellView, dataTable, filterSelect, filterSelectCompact, fmtNum, formDialog, h, hashFor, kv, money, resourceCellView, RISK_STATUS_OPTIONS, riskStatusChip, searchBar, sourceCell, sourceSelectOptions, toast, uid, USER_STATUS_OPTIONS } from '../core.js';

export async function renderReports(params) {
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

export async function renderUserList(params) {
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
      label: '搜索',
      num: true,
      class: 'hide-md',
      render: (u) => fmtNum(u.search_count || 0),
    },
    {
      label: '近期搜索词',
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
