// ???????????????
import { $, afterMutation, api, applyBrandChrome, auth, badge, button, dataTable, drawerSection, errorMessage, filterSelect, fmtCompact, fmtNum, fmtTime, formActions, formCard, h, hashFor, JOBS, jobTile, kv, LABELS, openDrawer, panel, refreshButton, tile, time, toast } from '../core.js';

export function brandField(name, label, value, placeholder) {
  return h('label', { class: 'field' },
    h('span', { text: label }),
    h('input', { type: 'text', name, value: value || '', placeholder, autocomplete: 'off' }));
}

// ---------------------------------------------------------------------------- withdrawals

export async function renderTaskQueue(params) {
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

export async function renderSystemSettings() {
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

export async function renderPermissions() {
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
