// ????????????
import { $, afterMutation, api, button, dataTable, errorMessage, extLink, fmtCompact, fmtNum, fmtPct, fmtTime, formDialog, h, hashFor, JOBS, jobTile, LABELS, money, panel, refreshButton, run, searchChart, switchEl, tile, toast, todoTile, updateCounts } from '../core.js';

export async function renderOverview(params = new URLSearchParams()) {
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

  const runtime = ov.search_runtime || {};
  const embPool = runtime.embedding_pool || {};
  const leafPool = runtime.remote_leaf_pool || {};
  const lastCost = runtime.last_query_cost || null;
  const qf = Number(runtime.quality_factor ?? 1);
  const searchRuntime = h('div', {},
    h('h2', { class: 'group-title', text: '搜索资源池' }),
    h('div', { class: 'tiles' },
      tile('质量因子', `${Math.round(qf * 100)}%`, runtime.quality_factor_enabled ? `自适应降载已启用 · 观测 ${runtime.quality_observed_latency_ms || 0} ms` : `仅观测 · 目标 ${runtime.quality_target_ms || 0} ms`),
      tile('向量嵌入池', `${fmtNum(embPool.in_flight || 0)} / ${fmtNum(embPool.limit || 0)}`, `等待 ${fmtNum(embPool.waiting || 0)} · 最大等待 ${fmtNum(embPool.max_wait_ms || 0)} ms`),
      tile('远程 Leaf 池', `${fmtNum(leafPool.in_flight || 0)} / ${fmtNum(leafPool.limit || 0)}`, `等待 ${fmtNum(leafPool.waiting || 0)} · 最大等待 ${fmtNum(leafPool.max_wait_ms || 0)} ms`),
      tile('过载观测', fmtNum(runtime.overloaded_observations || 0), `降级查询 ${fmtNum(runtime.degraded_queries || 0)} · 降级观测 ${fmtNum(runtime.degraded_observations || 0)}`),
      tile('最近查询成本', lastCost ? `${fmtNum(lastCost.estimated_units)} 单位` : '—', lastCost ? `召回 ${fmtNum(lastCost.effective_recall)} · 词 ${lastCost.query_terms} · 番号 ${lastCost.media_codes}${lastCost.vector_requested ? ' · 向量' : ''}` : '尚无查询')));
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

  const funnel = an.funnel || {};
  const funnelSummary = h('div', {},
    h('h2', { class: 'group-title', text: '搜索漏斗' }),
    h('div', { class: 'tiles' },
      tile('结果下发 served', fmtCompact(funnel.served || 0), '每次实际发出的结果页'),
      tile('已曝光 impression', fmtCompact(funnel.impression || 0), `曝光/下发 ${(Number(funnel.impression_rate || 0) * 100).toFixed(1)}%`),
      tile('结果点击', fmtCompact(funnel.click || 0), `点击/曝光 ${(Number(funnel.click_rate || 0) * 100).toFixed(1)}%`)));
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
    funnelSummary,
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
    searchRuntime,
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

export function hotWindowTabs(current, q = '') {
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

export async function renderHotKeywords(params) {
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

export async function renderHotCategories() {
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
