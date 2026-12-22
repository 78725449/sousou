// ???????????????
import { renderAdOrders, renderAdSlots } from './views/ads.js';
import { renderBots } from './views/bot_menu.js';
import { renderClonedBots, renderDiscoveryMetrics, renderSubBots } from './views/bots.js';
import { renderCollection, renderCollectionDocs, renderCollectionItems, renderContent, renderSubmissionQueue } from './views/collection.js';
import { $, api, auth, currentBrandState, errorMessage, h, panel, refreshCounts, s, setBrandState } from './core.js';
import { renderHotCategories, renderHotKeywords, renderOverview } from './views/dashboard.js';
import { renderEarningRules, renderFinanceOverview, renderPaymentChannels, renderPayments, renderTransactions, renderWallets, renderWithdrawals } from './views/finance.js';
import { configureNavigation } from './navigation.js';
import { renderAudit, renderRanking } from './views/ranking.js';
import { renderAdmissionRules, renderHitRules, renderRuleCenter } from './views/rules.js';
import { renderPermissions, renderSystemSettings, renderTaskQueue } from './views/system.js';
import { renderReports, renderUserList } from './views/users.js';

export const SECTIONS = [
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

export const NAV_ICONS = {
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

export function navIcon(name) {
  const parts = NAV_ICONS[name] || NAV_ICONS.control;
  const svg = s('svg', {
    viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': 1.7,
    'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true',
  });
  for (const [tag, attrs] of parts) svg.append(s(tag, attrs));
  return svg;
}

export const NAV_GROUPS = [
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

export function parseRoute() {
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

export function pageHead(section, actions = []) {
  const group = NAV_GROUPS.find((g) => g.sections.includes(section.id));
  const crumbs = group && !group.direct
    ? [h('span', { text: group.label }), h('span', { class: 'crumb-sep', text: '/' }), h('strong', { 'aria-current': 'page', text: section.label })]
    : [h('strong', { 'aria-current': 'page', text: section.label })];
  return h('div', { class: 'page-bar', tabindex: '-1' },
    h('nav', { class: 'crumbs', 'aria-label': '当前位置' }, crumbs),
    actions.length ? h('div', { class: 'row' }, actions) : null);
}

export const LIST_SECTIONS = new Set([
  'user-list', 'ad-slots', 'ads-list', 'reports', 'content', 'keywords',
  'withdrawals', 'payments', 'transactions', 'audit',
  'task-queue', 'collection-items', 'bots', 'sub-bots',
  'hot-keywords', 'hot-categories',
  'ranking-newcomer', 'ranking-channel', 'ranking-group', 'ranking-video',
]);

export function normalizeListBody(body) {
  body.querySelectorAll('.panel').forEach((panel) => {
    const frag = document.createDocumentFragment();
    for (const child of [...panel.children]) {
      if (!child.classList.contains('panel-head')) frag.append(child);
    }
    panel.replaceWith(frag);
  });
  body.querySelectorAll('.tiles').forEach((t) => t.remove());
}

export function listShell(body, actions) {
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

export let renderSeq = 0;

export let firstRoute = true;

export async function renderRoute({ focus = false } = {}) {
  const main = $('#main');
  if (!main) return;
  const { section, params } = parseRoute();
  for (const a of document.querySelectorAll('.nav a')) {
    if (a.dataset.section === section.id) a.setAttribute('aria-current', 'page');
    else a.removeAttribute('aria-current');
  }
  if (firstRoute) firstRoute = false;
  else syncNavGroup(section.id);
  document.title = `${section.label} · ${currentBrandState().name}运营后台`;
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

export const NAV_COLLAPSE_KEY = 'sousou.admin.nav.collapsed';

export const navDesktop = window.matchMedia('(min-width: 860px)');

export const navState = {
  open: new Set(),
  collapsed: (() => {
    try { return localStorage.getItem(NAV_COLLAPSE_KEY) === '1'; } catch { return false; }
  })(),
};

export function setNavCollapsed(collapsed) {
  navState.collapsed = collapsed;
  try { localStorage.setItem(NAV_COLLAPSE_KEY, collapsed ? '1' : '0'); } catch { /* private mode */ }
  syncShellCollapse();
}

export function syncShellCollapse() {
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

export function setNavGroupOpen(groupId, open) {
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

export function syncNavGroup(sectionId) {
  const group = NAV_GROUPS.find((g) => g.sections.includes(sectionId));
  if (group) setNavGroupOpen(group.id, true);
}

export function renderShell() {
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
    h('div', { class: 'brand-text' }, h('b', { text: currentBrandState().name }), h('span', { text: '运营后台' })),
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

export function renderLogin(message = '') {
  document.title = `${currentBrandState().name}运营后台`;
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
  h('h1', { text: `${currentBrandState().name}运营后台` }),
  h('label', { class: 'field', for: 'login-token' }, h('span', { text: '管理口令' }), input),
  h('label', { class: 'check', for: 'login-remember' }, remember, '在这台设备上记住'),
  error,
  submit);
  $('#app').replaceChildren(h('main', { class: 'login' }, form));
  input.focus();
}

export let routerBound = false;

export async function start() {
  try {
    const data = await api('/api/admin/brand');
    if (data?.brand) setBrandState(data.brand);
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

configureNavigation({ renderRoute, parseRoute, renderLogin });

export function boot() {
  if (auth.token) start();
  else renderLogin();
}
