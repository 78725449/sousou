// BOT 列表与克隆 BOT 管理。
import { afterMutation, api, badge, button, dataTable, drawerSection, extLink, filterSelect, fmtNum, formDialog, h, hashFor, kpiRow, openDrawer, refreshButton, segmented, sourceCell, switchEl, time, toast, uid } from '../core.js';

export async function renderSubBots(params = new URLSearchParams()) {
  const channel = params.get('channel') || 'all';
  const beneficiary = params.get('beneficiary') || 'all';
  const status = params.get('status') || 'all';
  const q = params.get('q') || '';
  const qs = new URLSearchParams({ channel, beneficiary, status, q, tab: 'system' });
  // 菜单（品牌）列需要全部菜单列表作下拉，与 BOT 列表并行拉取
  const [data, menuRes] = await Promise.all([
    api('/api/admin/bot-instances?' + qs.toString()),
    api('/api/admin/menus').catch(() => ({ menus: [] })),
  ]);
  const menus = Array.isArray(menuRes?.menus) ? menuRes.menus : [];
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

  const primaryMenuName = (data.brand && data.brand.name) || menus[0]?.brand_name || brandName;

  /** 把后端解析的菜单（品牌）信息拼成文本标签。 */
  const menuLabelOf = (b) => b.menu_name || primaryMenuName;

  /**
   * 「菜单（品牌）」列：
   * - 系统 BOT：下拉（全部菜单 + 未绑定（继承主菜单）），改选调 POST /api/admin/bot-instances/{username}/menu
   * - 克隆 BOT：文本，继承父 BOT，不可改
   * - 未绑定：继承主菜单 · 品牌名
   */
  const menuCell = (b) => {
    const isClone = Boolean(b.owner_tg_uid) || b.kind === 'user' || Boolean(b.parent_bot_username);
    if (isClone) {
      const inherited = b.menu_inherited_from || b.parent_bot_username || '主 BOT';
      return h('div', { class: 'cell-main' },
        h('b', { text: `继承 @${inherited} · ${menuLabelOf(b)}` }),
        h('span', { class: 'sub', text: '克隆 BOT 跟随父 BOT 的菜单，不能单独改。' }));
    }
    // 系统 BOT（或环境变量托管的主 BOT）
    const sel = h('select', {
      class: 'input menu-bot-menu-select', 'aria-label': `@${b.bot_username} 的菜单（品牌）`,
      onchange: async (e) => {
        const raw = e.target.value;
        const menu_id = raw === '' ? null : Number(raw);
        try {
          await api(`/api/admin/bot-instances/${encodeURIComponent(b.bot_username)}/menu`, {
            method: 'POST', body: { menu_id },
          });
          const picked = menu_id == null ? null : menus.find((m) => Number(m.id) === menu_id);
          toast(menu_id == null
            ? `@${b.bot_username} 已改为继承主菜单`
            : `@${b.bot_username} 已绑定「${picked?.brand_name || menu_id}」`);
          await afterMutation();
        } catch (err) {
          toast(`绑定失败：${err?.message || err}`, 'error');
          await afterMutation();
        }
      },
    });
    const noneOpt = h('option', { value: '', text: '未绑定（继承主菜单）' });
    if (b.menu_id == null) noneOpt.selected = true;
    sel.append(noneOpt);
    for (const m of menus) {
      const o = h('option', { value: String(m.id), text: m.brand_name || `菜单 #${m.id}` });
      if (Number(m.id) === Number(b.menu_id)) o.selected = true;
      sel.append(o);
    }
    const bound = b.menu_id != null;
    const inherited = b.menu_inherited_from;
    const hint = bound
      ? ''
      : (inherited && String(inherited) !== String(b.bot_username)
        ? `继承 @${inherited} · ${menuLabelOf(b)}`
        : `继承主菜单 · ${menuLabelOf(b)}`);
    return h('div', { class: 'cell-main menu-bot-menu-cell' },
      sel,
      hint ? h('span', { class: 'sub', text: hint }) : null);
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
      { label: '菜单（品牌）', render: menuCell },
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

export async function renderDiscoveryMetrics(params = new URLSearchParams()) {
  const days = Number(params.get('days')) === 30 ? 30 : 7;
  const data = await api(`/api/admin/discovery/metrics?days=${days}`);
  const top = Array.isArray(data.top_not_interested) ? data.top_not_interested : [];
  const go = (patch) => {
    location.hash = hashFor('discovery-metrics', { days, ...patch });
  };
  const kpis = kpiRow([
    { label: `曝光（近 ${days} 天）`, value: fmtNum(data.impressions || 0), hint: '发现页推荐与分类页曝光（统一 traffic_events）' },
    { label: '点击', value: fmtNum(data.clicks || 0), hint: '推荐深链点击 / 打开内容' },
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

export async function renderClonedBots(params = new URLSearchParams()) {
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

  const beneficiaryCell = (b) => {
    const p = b.beneficiary || b.source_profile || {};
    const uid = p.uid || b.source_uid || b.owner_tg_uid || 0;
    const nickname = String(p.nickname || '').trim();
    const username = String(p.username || '').trim();
    const top = nickname || (username ? `@${username}` : `用户 ${uid}`);
    const bottom = username ? `@${username}` : String(uid);
    return h('div', { class: 'cell-main' },
      h('b', { text: top, title: `UID ${uid}` }),
      h('span', { class: 'sub' },
        username ? extLink(`https://t.me/${username}`, bottom) : bottom,
        h('span', { class: 'muted', text: ` ? UID ${uid}` })));
  };
  const channelCell = (b) => {
    const c = b.channel_bot || {};
    const username = c.username || b.parent_bot_username || '';
    const title = c.title || (username ? `@${username}` : '主系统 BOT');
    return h('div', { class: 'cell-main' },
      h('b', { text: title }),
      username ? h('span', { class: 'sub' }, extLink(`https://t.me/${username}`, `跟随 @${username}`)) : null);
  };
  const botCell = (b) => {
    const bot = b.bot || {};
    const username = bot.username || b.bot_username;
    const name = bot.name || b.bot_name || `@${username}`;
    return h('div', { class: 'cell-main' },
      h('b', { text: name }),
      h('span', { class: 'sub' }, extLink(`https://t.me/${username}`, `@${username}`)));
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
      { label: '渠道', render: channelCell },
      { label: '受益人', render: beneficiaryCell },
      { label: 'BOT', render: botCell },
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
