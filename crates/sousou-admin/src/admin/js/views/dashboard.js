// ????????????
import { afterMutation, api, badge, button, dataTable, errorMessage, extLink, fmtCompact, fmtNum, fmtPct, fmtTime, formDialog, h, hashFor, JOBS, jobTile, LABELS, money, panel, refreshButton, run, searchChart, switchEl, tile, toast, todoTile, updateCounts } from '../core.js';
import { renderCurrentRoute } from '../navigation.js';

// 控制中心自动刷新：模块级定时器 + localStorage 记忆（重新渲染不会叠加 interval）。
const AUTO_KEY = 'sousou.admin.overview.autorefresh';
let autoTimer = 0;
let autoSecs = 0;
try { autoSecs = Number(localStorage.getItem(AUTO_KEY)) || 0; } catch { /* private mode */ }
if (![0, 30, 60].includes(autoSecs)) autoSecs = 0;

function scheduleAuto(secs) {
  if (autoTimer) { clearInterval(autoTimer); autoTimer = 0; }
  const v = [0, 30, 60].includes(Number(secs)) ? Number(secs) : 0;
  // 记住当前选择：下一次 re-render（自动刷新/手动刷新/切时间范围）要用它，
  // 否则新渲染会拿模块初始值把刚设好的定时器顶掉。
  autoSecs = v;
  if (!v) return;
  autoTimer = setInterval(() => {
    // 页面不可见 / 已离开控制中心 → 停掉（离开由 hashchange 重渲染接管）。
    if (document.visibilityState !== 'visible' || !location.hash.startsWith('#overview')) {
      clearInterval(autoTimer);
      autoTimer = 0;
      return;
    }
    renderCurrentRoute();
  }, v * 1000);
}

export async function renderOverview(params = new URLSearchParams()) {
  const days = [1, 7, 30].includes(Number(params.get('days'))) ? Number(params.get('days')) : 7;
  const [ov, an, health, peerSummary, discovery] = await Promise.all([
    api(`/api/admin/overview?days=${days}`),
    api(`/api/admin/analytics?days=${days}&top=50`),
    api('/api/health').catch(() => ({ status: 'error' })),
    // 收录主体分布（频道 / 群组 / 已接管 / 待索引）；summary 不受筛选影响。
    api('/api/admin/peers/manage?limit=1').catch(() => null),
    // 发现页反馈闭环摘要：接口只认 1..90 天，这里固定近 7 天。
    api('/api/admin/discovery/metrics?days=7').catch(() => null),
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
    h('div', { class: 'section-head' },
      h('h2', { class: 'group-title', text: '搜索分析' }), rangeTabs),
    h('div', { class: 'tiles' },
      tile('搜索次数', fmtCompact(an.total_queries)),
      tile('搜索用户', fmtCompact(an.unique_users)),
      tile('平均耗时', `${Math.round(an.avg_latency_ms)} ms`),
      tile('零结果率', `${(an.zero_result_rate * 100).toFixed(1)}%`, '越低越好')));

  // ---------------------------------------------------------------- Zone 2 今日核心指标
  // 数据：overview.daily_stats（北京时间自然日，随顶部时间范围 days=1|7|30，升序，最后一项 = 今天）。
  const dailyStats = Array.isArray(ov.daily_stats) ? ov.daily_stats : [];
  const todayStat = dailyStats.length ? dailyStats[dailyStats.length - 1] : null;
  const yesterdayStat = dailyStats.length > 1 ? dailyStats[dailyStats.length - 2] : null;
  // 环比：昨日为 0 或无昨日数据时不显示（避免 "∞%" / 误导）。
  const deltaHint = (cur, prev) => {
    if (prev == null || Number(prev) === 0 || cur == null) return null;
    const d = ((Number(cur) - Number(prev)) / Number(prev)) * 100;
    const arrow = d > 0 ? '↑' : d < 0 ? '↓' : '→';
    return `较昨日 ${arrow} ${Math.abs(d).toFixed(0)}%`;
  };
  const sparkline = (vals) => {
    const list = vals.map((v) => Number(v) || 0);
    const max = Math.max(...list, 1);
    return list.map((v) => { const n = Math.max(1, Math.round((v / max) * 8)); return '▁▂▃▄▅▆▇█'[Math.min(7, n - 1)]; }).join('');
  };
  // 告警阈值：用 status 前缀给 tile 加 attention 边框（alert 用 bad 色，warn 用 warn 色）。
  // tile() 是 core.js 的组件，不能加 class → 这里自己包一层 div.tile 支持 attention。
  const alertTile = (label, value, hint, level) => {
    if (!level) return tile(label, value, hint);
    return h('div', { class: `tile attention is-${level}` },
      h('span', { class: 'label', text: label }),
      h('span', { class: 'value', text: value }),
      hint ? h('span', { class: 'hint', text: hint }) : null);
  };
  // 今日零结果率告警：>30% warn，>50% alert；耗时 P95 >1500ms warn，>3000ms alert。
  const zeroRate = todayStat && todayStat.searches > 0 ? todayStat.zero_results / todayStat.searches : null;
  const zeroRateLevel = zeroRate == null ? null : (zeroRate > 0.5 ? 'alert' : zeroRate > 0.3 ? 'warn' : null);
  // 昨日零结果率（同口径 = zero_results / searches），用于比率环比；避免拿「次数」比「率」。
  const yesterdayZeroRate = yesterdayStat && yesterdayStat.searches > 0
    ? yesterdayStat.zero_results / yesterdayStat.searches : null;
  const zeroRateDelta = (zeroRate != null && yesterdayZeroRate != null && yesterdayZeroRate > 0)
    ? `较昨日 ${zeroRate >= yesterdayZeroRate ? '↑' : '↓'} ${Math.abs((zeroRate - yesterdayZeroRate) * 100).toFixed(1)} pt`
    : null;
  const p95 = todayStat ? Number(todayStat.p95_latency_ms || 0) : 0;
  const p95Level = todayStat && p95 > 3000 ? 'alert' : todayStat && p95 > 1500 ? 'warn' : null;
  const todayKpis = todayStat
    ? h('div', {},
      h('h2', { class: 'group-title', text: `今日核心指标（近 ${days} 天）` }),
      h('div', { class: 'tiles' },
        tile('今日搜索', fmtCompact(todayStat.searches),
          [deltaHint(todayStat.searches, yesterdayStat?.searches), `近${days}天 ${sparkline(dailyStats.map((d) => d.searches))}`].filter(Boolean).join(' · ')),
        tile('今日搜索用户', fmtCompact(todayStat.search_users), deltaHint(todayStat.search_users, yesterdayStat?.search_users)),
        tile('今日新增用户', fmtCompact(todayStat.new_users), deltaHint(todayStat.new_users, yesterdayStat?.new_users)),
        alertTile('今日零结果率', zeroRate == null ? '—' : `${(zeroRate * 100).toFixed(1)}%`,
          [zeroRateLevel === 'alert' ? '告警：> 50%' : zeroRateLevel === 'warn' ? '关注：> 30%' : '越低越好',
            zeroRateDelta].filter(Boolean).join(' · '),
          zeroRateLevel),
        tile('今日平均耗时', `${Math.round(todayStat.avg_latency_ms)} ms`, deltaHint(todayStat.avg_latency_ms, yesterdayStat?.avg_latency_ms)),
        alertTile('今日 P95 耗时', todayStat.searches > 0 ? `${Math.round(p95)} ms` : '—',
          [p95Level === 'alert' ? '告警：> 3000 ms' : p95Level === 'warn' ? '关注：> 1500 ms' : '近 95% 请求低于此值'].join(''),
          p95Level),
        tile('今日广告消耗', money(todayStat.ad_spend_cents), deltaHint(todayStat.ad_spend_cents, yesterdayStat?.ad_spend_cents)),
        tile('今日充值', money(todayStat.recharged_cents), deltaHint(todayStat.recharged_cents, yesterdayStat?.recharged_cents))))
    : null;

  const funnel = an.funnel || {};
  const ads = funnel.ads || {};
  const clickObs = funnel.click_observable !== false;
  const adSub = ads.click_rate == null
    ? `广告曝光 ${fmtCompact(ads.impressions || 0)}`
    : `广告点击率 ${(Number(ads.click_rate) * 100).toFixed(1)}% · 曝光 ${fmtCompact(ads.impressions || 0)}`;
  // 漏斗分组：一组一个小标题 + 该组 tile 行，避免 8 个 tile 平铺时看不出层次。
  const funnelGroup = (title, tiles) => h('div', { class: 'funnel-group' },
    h('h3', { class: 'group-title', text: title }),
    h('div', { class: 'tiles' }, tiles));
  const funnelSummary = h('div', {},
    h('h2', { class: 'group-title', text: '搜索漏斗（按可观测口径）' }),
    funnelGroup('自然结果', [
      tile('自然结果下发', fmtCompact(funnel.served || 0), 'surface=search_results'),
      tile('首屏曝光', fmtCompact(funnel.impression || 0), `曝光/下发 ${(Number(funnel.impression_rate || 0) * 100).toFixed(1)}%`),
      tile('自然结果点击', clickObs ? fmtCompact(funnel.click || 0) : '不可观测', clickObs ? `点击/曝光 ${(Number(funnel.click_rate || 0) * 100).toFixed(1)}%` : 'Bot 原帖不可观测；MiniApp 结果打开单列'),
    ]),
    funnelGroup('交互信号', [
      tile('Inline 选中', fmtCompact(funnel.inline_chosen || 0), 'chosen_inline_result · 非结果点击'),
      tile('MiniApp 点赞', fmtCompact(funnel.miniapp_like || 0), '显式点赞 · 非结果点击'),
      tile('MiniApp 结果打开', fmtCompact(funnel.miniapp_result_open || 0), '直开前上报 · 独立语义 · 按用户+任务+doc 幂等'),
    ]),
    funnelGroup('广告', [
      tile('广告曝光', fmtCompact(ads.impressions || 0), 'ads.impressions'),
      tile('广告点击', fmtCompact(funnel.ad_click || 0), adSub),
      tile('广告点击率', ads.click_rate == null ? '—' : `${(Number(ads.click_rate) * 100).toFixed(1)}%`, 'ads.click_rate · 点击/曝光'),
    ]),
    funnelGroup('深链到达', [
      tile('深链到达', fmtCompact(funnel.deep_link_click || 0), 'bot_start · surface=deep_link'),
    ]));
  const analyticsDetails = h('div', {},
    h('div', { class: 'cols section-gap' },
      panel(`近 ${days} 天搜索量`, h('div', { class: 'chart-box' }, searchChart(an.daily, days)), { hint: '时间范围在「搜索分析」标题右侧切换' }),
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

  const adapterRows = Array.isArray(m.adapter_health) ? m.adapter_health : [];
  const adapterStateLabel = { healthy: '健康', open: '熔断', half_open: '半开探测' };
  const adapterHealth = panel('适配器健康', dataTable({
    caption: '适配器健康与熔断', rows: adapterRows, selectable: false,
    empty: '暂无适配器调用记录。',
    columns: [
      { label: '适配器', render: (a) => h('span', { class: 'wrap-anywhere', text: a.adapter_key }) },
      { label: '状态', render: (a) => adapterStateLabel[a.state] || a.state },
      { label: '连续失败', num: true, render: (a) => fmtNum(a.consecutive_failures || 0) },
      { label: '累计成功 / 失败', num: true, render: (a) => `${fmtNum(a.total_successes || 0)} / ${fmtNum(a.total_failures || 0)}` },
      { label: '最近错误', render: (a) => h('span', { class: 'wrap-anywhere', text: a.last_error || '—', title: a.last_error || '' }) },
      { label: '最近更新', render: (a) => fmtTime(a.updated_at || a.last_failure_at || a.last_success_at) },
      { label: '操作', render: (a) => a.state === 'healthy' ? h('span', { class: 'muted', text: '—' }) : button('重置', async () => {
        await api('/api/admin/adapter-health/reset', { method: 'POST', body: { adapter_key: a.adapter_key } });
        toast(`已重置 ${a.adapter_key}`);
        await afterMutation();
      }, 'btn btn-sm') },
    ],
  }), { hint: '单适配器失败达到阈值后熔断；冷却结束只放行一个探针，成功后自动恢复。' });

  const trendWindowSelect = h('select', { 'aria-label': '供需趋势时间窗' },
    [['today', '今天'], ['3d', '近三天'], ['7d', '近七天'], ['month', '近一月'], ['3m', '近三月']].map(([value, label]) =>
      h('option', { value, text: label, selected: value === '7d' ? true : null })));
  const trendOut = h('div', {}, h('p', { class: 'empty', text: '按需运行供需趋势；需求侧与供给侧分开，不注入搜索或排序。' }));
  const runTrends = async () => {
    const report = await api(`/api/admin/trends?window=${encodeURIComponent(trendWindowSelect.value)}&top=30`);
    const demand = new Map(report.demand.rows.map((row) => [row.group_id, row]));
    const supply = new Map(report.supply.rows.map((row) => [row.group_id, row]));
    const ids = [...new Set([...demand.keys(), ...supply.keys()])];
    const metric = (row, name) => row?.metrics?.find((m) => m.name === name) || null;
    const fmtMetric = (row, name) => {
      const m = metric(row, name);
      if (!m || m.denominator === 0 || m.value == null) return '—';
      return `${fmtPct(m.numerator, m.denominator)} (${fmtNum(m.numerator)}/${fmtNum(m.denominator)})`;
    };
    const rows = ids.map((id) => {
      const d = demand.get(id);
      const s = supply.get(id);
      return { group: d || s, d, s };
    });
    const summary = h('div', { class: 'tiles' },
      tile('需求搜索总量', fmtCompact(report.demand.total_searches), `${report.window.label} · search_logs`),
      tile('供给文档分母', fmtCompact(report.supply.total_documents), `${report.window.label} · 非卡片已索引`),
      tile('供给发布主体', fmtCompact(report.supply.total_publishers), 'indexed_documents'),
      tile('词族版本', `v${report.term_group_registry_version}`, `${report.algorithm_version} · ${report.term_group_source}`));
    const table = dataTable({
      caption: '供需趋势（TermGroup）', rows, selectable: false,
      columns: [
        { label: '词族', render: (r) => h('div', {}, h('strong', { text: r.group.canonical }), h('span', { class: 'muted', text: ` #${r.group.group_id}` })) },
        { label: '别名', render: (r) => (r.group.aliases || []).join(' / ') || '—' },
        { label: '语言/文字', render: (r) => `${r.group.language} · ${r.group.script}` },
        { label: '需求搜索占比', num: true, render: (r) => fmtMetric(r.d, 'demand_search_share') },
        { label: '需求零结果率', num: true, render: (r) => fmtMetric(r.d, 'demand_zero_result_rate') },
        { label: '供给文档占比', num: true, render: (r) => fmtMetric(r.s, 'supply_document_share') },
        { label: '供给主体占比', num: true, render: (r) => fmtMetric(r.s, 'supply_publisher_share') },
      ],
    });
    trendOut.replaceChildren(summary, table);
  };
  const trendPanel = h('div', { class: 'section-gap' },
    panel('供需趋势（TermGroup）', trendOut, {
      actions: [trendWindowSelect, button('运行趋势', runTrends)],
      hint: '需求侧与供给侧分开计算；供给侧用 indexed_documents 真实分母，不替代热搜榜、不自动注入查询。',
    }));

  const indexReconcileOut = h('div', {}, h('p', { class: 'empty', text: '按需运行词法索引对账；只读，不修改 DB 或索引。' }));
  const runIndexReconcile = async () => {
    const res = await api('/api/admin/index/reconcile?only_drift=true&limit=20');
    const delta = Number(res.index_delta || 0);
    const summary = h('div', { class: 'tiles' },
      tile('DB 已索引', fmtCompact(res.db_indexed_docs || 0), `${fmtCompact(res.db_peers || 0)} 个主体`),
      tile('词法索引可搜', fmtCompact(res.index_indexed_docs || 0), `${fmtCompact(res.index_peers || 0)} 个主体 · 差值 ${delta > 0 ? '+' : ''}${fmtCompact(delta)}`),
      tile('漂移主体', fmtCompact(res.drift_peers || 0), res.drift_peers ? '存在 DB↔索引差异' : 'DB 与索引一致'),
      tile('本次返回', fmtCompact(res.returned || 0), res.truncated ? '已截断，仅显示前 20 个漂移主体' : '按主体 ID 排序'));
    const rows = Array.isArray(res.items) ? res.items : [];
    const table = rows.length ? dataTable({
      caption: '主体级词法索引对账', rows, selectable: false,
      columns: [
        { label: '主体 ID', render: (r) => String(r.peer_id) },
        { label: 'DB 已索引', num: true, render: (r) => fmtNum(r.db_indexed_docs) },
        { label: 'DB 隐藏', num: true, render: (r) => fmtNum(r.db_hidden_docs) },
        { label: '索引条数', num: true, render: (r) => fmtNum(r.index_indexed_docs) },
        { label: '差值', num: true, render: (r) => (r.index_delta > 0 ? `+${r.index_delta}` : String(r.index_delta)) },
        { label: '状态', render: (r) => badge(LABELS.indexDrift, r.status) },
        { label: 'DB 最新', render: (r) => `${fmtTime(r.db_latest_post_at)}${r.db_latest_message_id != null ? ` · #${r.db_latest_message_id}` : ''}` },
        { label: '索引最新', render: (r) => `${fmtTime(r.index_latest_post_at)}${r.index_latest_message_id != null ? ` · #${r.index_latest_message_id}` : ''}` },
      ],
    }) : h('p', { class: 'empty', text: 'DB 与词法索引一致（无漂移主体）。' });
    indexReconcileOut.replaceChildren(summary, table);
  };
  const indexReconcile = h('div', { class: 'section-gap' },
    panel('主体级词法索引对账', indexReconcileOut, {
      actions: [button('运行对账', runIndexReconcile)],
      hint: '只读比较 DB 可索引行与词法索引可检索条数；不扫描 stored document，不修复漂移。',
    }));

  // ---------------------------------------------------------------- Zone 0 顶部体检条
  const healthStatus = health?.status === 'ok' ? 'ok' : 'error';
  const catalog = ov.index_catalog || null;
  const catalogFailures = Number(catalog?.failures || 0);
  const sideEffect = m.side_effect || {};
  const sideEffectFailed = Number(sideEffect.failed || 0);
  const jobsState = ov.jobs || {};
  // 心跳判定与 core.js 的 jobTile 完全一致（failing = 最近错误晚于最近成功；stale = 超过 staleMin 没有成功）。
  const jobIssues = JOBS.map(([key, label, staleMin]) => {
    const b = jobsState[key] || {};
    const lastOk = b.last_ok ? new Date(b.last_ok).getTime() : 0;
    const lastErr = b.last_error_at ? new Date(b.last_error_at).getTime() : 0;
    const failing = lastErr > lastOk;
    const stale = staleMin != null && (!lastOk || Date.now() - lastOk > staleMin * 60000);
    return { label, failing, stale };
  });
  const failingJobs = jobIssues.filter((j) => j.failing);
  const staleJobs = jobIssues.filter((j) => !j.failing && j.stale);
  const adapterIssues = adapterRows.filter((a) => a.state !== 'healthy');
  const openAdapters = adapterRows.filter((a) => a.state === 'open');
  const todos = [
    ['待审广告', f.pending_ad_reviews || 0, hashFor('ads-list', { status: 'pending_review' })],
    ['待投放广告', f.pending_ad_dispatch || 0, hashFor('ads-list', { status: 'dispatching' })],
    ['投放异常', f.ad_delivery_issues || 0, hashFor('ads-list', { status: 'delivery_issue' })],
    ['待处理提现', f.pending_withdrawals || 0, hashFor('withdrawals', { status: 'pending' }),
      f.pending_withdrawals > 0 ? `合计 ${money(f.pending_withdrawal_cents)}` : null],
    ['待处理风险', f.open_reports || 0, hashFor('reports', { status: 'open' })],
    ['待审频道', f.pending_peer_reviews || 0, hashFor('submission-queue', { status: 'pending_review' })],
  ];
  const todoTotal = todos.reduce((sum, [, count]) => sum + count, 0);
  const badItems = [
    healthStatus !== 'ok' ? `健康检查 ${health?.status || 'error'}` : null,
    Number(ingest.failed_batches || 0) > 0 ? `发布批次失败 ${fmtNum(ingest.failed_batches)}` : null,
    catalogFailures > 0 ? `索引目录失败 ${fmtNum(catalogFailures)}` : null,
    sideEffectFailed > 0 ? `副作用失败 ${fmtNum(sideEffectFailed)}` : null,
    openAdapters.length ? `适配器熔断 ${openAdapters.length}` : null,
  ].filter(Boolean);
  const warnItems = [
    failingJobs.length ? `心跳出错 ${failingJobs.length}（${failingJobs.map((j) => j.label).join('、')}）` : null,
    staleJobs.length ? `心跳超时 ${staleJobs.length}（${staleJobs.map((j) => j.label).join('、')}）` : null,
    todoTotal > 0 ? `待办 ${fmtNum(todoTotal)}` : null,
    m.active_publish_lock ? `发布锁：${m.active_publish_lock.owner}` : null,
  ].filter(Boolean);
  const healthLevel = badItems.length ? 'bad' : (warnItems.length ? 'warn' : 'good');
  const healthLabel = healthLevel === 'bad'
    ? `🔴 ${badItems.length} 项异常`
    : (healthLevel === 'warn' ? `🟡 ${warnItems.length} 项需关注` : '🟢 全部正常');
  const refreshedAt = new Date().toLocaleTimeString('zh-CN', { hour12: false });
  // 自动刷新：30s / 60s / 关，localStorage 记住选择；只在控制中心重新抓数据（不切路由）。
  const autoSelect = h('select', {
    'aria-label': '自动刷新间隔',
    class: 'health-auto',
    onchange: () => {
      const v = Number(autoSelect.value) || 0;
      try { localStorage.setItem(AUTO_KEY, String(v)); } catch { /* private mode */ }
      scheduleAuto(v);
    },
  },
    [['0', '不自动刷新'], ['30', '每 30 秒'], ['60', '每 60 秒']].map(([v, text]) =>
      h('option', { value: v, text, selected: Number(v) === autoSecs ? true : null })));
  scheduleAuto(autoSecs);
  const healthBar = h('div', { class: `health-bar is-${healthLevel}` },
    h('span', { class: 'health-pill', text: healthLabel }),
    h('span', { class: 'health-counts muted', text: [
      `待办 ${fmtNum(todoTotal)}`,
      `心跳异常 ${fmtNum(failingJobs.length + staleJobs.length)}`,
      `熔断适配器 ${fmtNum(openAdapters.length)}`,
      `文档 ${fmtCompact(m.total_documents)}`,
    ].join(' · ') }),
    badItems.length || warnItems.length
      ? h('span', { class: 'health-detail muted', text: [...badItems, ...warnItems].join('；') })
      : null,
    h('span', { class: 'health-stamp muted' },
      h('span', { text: `数据刷新于 ${refreshedAt}` }), ' ', autoSelect));

  // ---------------------------------------------------------------- Zone 1 待办收件箱
  const todoGroup = (title, items) => h('div', { class: 'section-gap' },
    h('h3', { class: 'group-title', text: title }),
    h('div', { class: 'tiles' }, items));
  const adapterTodoNav = h('div', { class: 'section-gap' },
    h('h3', { class: 'group-title', text: '系统' }),
    h('a', { class: `tile${adapterIssues.length ? ' attention' : ''}`, href: '#overview' },
      h('span', { class: 'label', text: '熔断适配器' }),
      h('span', { class: 'value', text: fmtNum(adapterIssues.length) }),
      h('span', { class: 'hint', text: adapterIssues.length ? '在下方「系统健康」里重置' : '没有待处理' })));
  const todoInbox = h('div', {},
    h('h2', { class: 'group-title', text: '待处理' }),
    todoTotal === 0
      ? h('p', { class: 'muted', text: '没有待办 ✓' })
      : h('div', {},
        todoGroup('钱', todos.slice(0, 4).map(([label, count, href, hint]) => todoTile(label, count, href, hint))),
        todoGroup('内容', todos.slice(4).map(([label, count, href]) => todoTile(label, count, href))),
        adapterTodoNav));

  // ---------------------------------------------------------------- Zone 5 系统健康（默认折叠）
  const indexCatalogRow = h('p', { class: catalogFailures > 0 ? 'attention' : 'muted' },
    h('strong', { text: '索引目录：' }),
    catalogFailures === 0
      ? h('span', { text: '正常' })
      : h('span', { text: `失败 ${fmtNum(catalogFailures)} 次${catalog?.last_error ? ` · 最近错误 ${catalog.last_error}` : ''}` }));
  const sideEffectRow = h('p', { class: sideEffectFailed > 0 ? 'attention' : 'muted' },
    h('strong', { text: '搜索副作用队列：' }),
    h('span', { text: `失败 ${fmtNum(sideEffectFailed)} · 排队 ${fmtNum(sideEffect.queued || 0)}` }),
    sideEffectFailed > 0 && sideEffect.last_error
      ? h('span', { class: 'muted', text: ` · 最近错误 ${sideEffect.last_error}` })
      : null);
  const healthSummaryText = [
    `心跳 ${JOBS.length} 项`,
    `适配器 ${adapterRows.length} 项`,
    `目录失败 ${fmtNum(catalogFailures)}`,
    `副作用失败 ${fmtNum(sideEffectFailed)}`,
    `待办 ${fmtNum(todoTotal)}`,
  ].join(' · ');
  const healthFold = h('details', { class: 'health-fold' },
    h('summary', {}, h('span', { text: '系统健康' }), h('span', { class: 'muted health-fold-sum', text: healthSummaryText })),
    h('div', { class: 'health-fold-body' },
      h('h2', { class: 'group-title', text: '采集与发布' }),
      h('div', { class: 'tiles' },
        tile('到达文档', fmtCompact(ingest.docs_received || 0), `已入库 ${fmtCompact(ingest.docs_stored || 0)} · 隐藏 ${fmtCompact(ingest.docs_hidden || 0)}`),
        tile('可搜索文档', fmtCompact(ingest.docs_searchable || 0), `平均耗时 ${msLabel(ttsAvg)} · P95 ${msLabel(ttsP95)}`),
        tile('发布批次', fmtNum(ingest.batches || 0), `失败 ${fmtNum(ingest.failed_batches || 0)} · 进行中 ${fmtNum(ingest.pending_batches || 0)}`),
        tile('最近发布', ingest.last_publish_at ? fmtTime(ingest.last_publish_at) : '—', `世代 #${ingest.last_generation || 0} · ${publishLockText}`),
        tile('采集任务终态', `${fmtNum(m.crawl_indexed || 0)} / ${fmtNum(m.crawl_rejected || 0)} / ${fmtNum(m.crawl_failed || 0)}`, '已收录 / 已拒绝 / 失败')),
      h('h2', { class: 'group-title', text: '后台任务' }),
      h('div', { class: 'tiles' }, JOBS.map(([key, label, staleMin]) => jobTile(label, jobsState[key], staleMin))),
      adapterHealth,
      searchRuntime,
      h('div', { class: 'section-gap' }, indexCatalogRow, sideEffectRow),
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
      indexReconcile,
      trendPanel));

  // 收录主体分布：peers/manage 的 summary（全量，不受筛选影响）；取不到时整块不渲染。
  const assetSummary = peerSummary && peerSummary.summary ? peerSummary.summary : null;
  const assetBlock = assetSummary
    ? h('div', {},
      h('h2', { class: 'group-title', text: '内容资产' }),
      h('div', { class: 'tiles' },
        tile('收录总数', fmtCompact(assetSummary.total || 0)),
        tile('频道', fmtCompact(assetSummary.channel || 0)),
        tile('群组', fmtCompact(assetSummary.group || 0)),
        tile('已接管', fmtCompact(assetSummary.managed || 0), '已写群设置的群'),
        tile('待索引', fmtCompact(assetSummary.pending || 0), '未索引主体')))
    : null;

  // 发现页反馈闭环摘要（近 7 天）：接口失败则整块不渲染。
  const discoverySummary = discovery
    ? h('div', { class: 'section-gap' },
      h('h2', { class: 'group-title', text: '发现页摘要（近 7 天）' }),
      h('div', { class: 'tiles' },
        tile('曝光', fmtNum(discovery.impressions || 0), '推荐与分类页曝光'),
        tile('点击', fmtNum(discovery.clicks || 0), '推荐深链点击 / 打开内容'),
        tile('不感兴趣', fmtNum(discovery.not_interested || 0), '已从该用户发现页过滤')),
      h('p', { class: 'muted' },
        h('a', { href: '#discovery-metrics', text: '查看明细 →' })))
    : null;

  const body = h('div', {},
    healthBar,
    todoInbox,
    m.total_documents === 0
      ? h('div', { class: 'callout section-gap' },
        h('span', { text: '索引是空的：用户现在搜不到任何内容。先配置渠道或在采集队列添加任务。' }),
        h('a', { class: 'btn btn-primary', href: '#submission-queue', text: '去审核' }))
      : null,
    todayKpis,
    analyticsSummary,
    h('h2', { class: 'group-title', text: '资金' }),
    h('div', { class: 'tiles' },
      tile('推广金余额', money(f.total_ad_balance_cents), '广告主尚未消耗的预付款'),
      tile('群主收益余额', money(f.total_earning_balance_cents), '可提现或兑换，属于应付款'),
      tile('累计充值', money(f.total_recharged_cents)),
      tile('今日广告消耗', money(f.ad_spend_today_cents), '按北京时间自然日')),
    assetBlock,
    h('h2', { class: 'group-title', text: '内容与流量' }),
    h('div', { class: 'tiles' },
      tile('索引内容', fmtCompact(m.total_documents), `其中视频 ${fmtCompact(m.total_videos)}`),
      tile('待采集任务', fmtCompact(m.queued_crawl_tasks)),
      tile('可用协议号', fmtNum(m.healthy_crawler_accounts)),
      tile('投放中广告', fmtNum(m.active_ad_campaigns))),
    funnelSummary,
    analyticsDetails,
    discoverySummary,
    h('div', { class: 'section-gap' },
      panel('机器人', ov.bots.length
        ? h('ul', { class: 'ranked' }, ov.bots.map((b) => h('li', {},
          extLink(`https://t.me/${b.username}`, `@${b.username}`), h('span', { class: 'muted', text: LABELS.mode[b.mode] || b.mode }))))
        : h('p', { class: 'empty', text: '没有配置机器人 Token。' }))),
    healthFold);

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
