// ??????????????????????
import { $, ADMISSION_STATUS_OPTIONS, afterMutation, api, badge, button, categoryChips, categorySelectOptions, channelCell, channelSelectOptions, CONTENT_KINDS, CONTENT_SOURCES, CONTENT_STATUS, contentCellView, dataTable, errorMessage, extLink, filterSelectCompact, fmtCompact, fmtNum, formDialog, h, hashFor, helpTip, indexSwitch, kv, LABELS, lifecycleChip, markChips, openDrawer, panel, PEER_KINDS, qualityTier, resourceCellView, ruleTabs, run, searchBar, segmented, selectMenu, sourceCell, sourceSelectOptions, telegramUrl, time, toast, uid, VISIBILITY_STATUS_OPTIONS } from '../core.js';

export async function takedownDialog({ target, reason = '', title = '下架内容', presetBlacklist = true }) {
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

export function takedownSummary(res) {
  if (res.scope === 'username_rule') return `@${res.username} 还没被收录，已提前拉黑`;
  if (res.scope === 'message') return `已删除消息 ${res.doc_id}`;
  return `已下架，删除 ${fmtNum(res.removed_documents)} 条索引`;
}

export async function renderContent(params, nav = {}) {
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

export async function renderCollectionItems(params) {
  return renderCollectionDocs(params);
}

export async function renderCollectionDocs(params, opts = {}) {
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

export function resourceTier(row) {
  const t = String((row && row.tier) || 'D').toUpperCase();
  return ['G', 'F', 'E', 'D'].includes(t) ? t : 'D';
}

export async function renderCollection(params, opts = {}) {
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

export async function renderSubmissionQueue(params) {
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
