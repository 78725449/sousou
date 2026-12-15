// 猫探 Mini App：首页「热搜 / 频道 / 群组 / 视频 / 新秀」+ 搜索（综合/8 类筛选/最新/未成年过滤）+ 发现 / 管理 / 我的。
//
// Everything rendered here is crawled, untrusted text: nodes are built with
// createElement/textContent only, and links pass through safeUrl(). The user's identity
// is never sent as a bare id; every request carries Telegram's signed initData, which
// the server verifies before personalising or recording anything.

const tg = window.Telegram && window.Telegram.WebApp;
const initData = (tg && tg.initData) || '';

try {
  if (tg) {
    tg.ready();
    tg.expand();
  }
} catch (_) { /* outside Telegram */ }

const DEFAULT_WINDOWS = [
  { code: 'today', label: '今天' },
  { code: '3d', label: '近三天' },
  { code: '7d', label: '近七天' },
  { code: 'month', label: '近一月' },
  { code: '3m', label: '近三月' },
];

const SEG_LABELS = { video: '视频', group: '群组', channel: '频道', content: '内容' };

const HOME_TABS = [
  { code: 'hot', label: '🔥热搜' },
  { code: 'new', label: '⭐新秀' },
  { code: 'channel', label: '🏆频道' },
  { code: 'group', label: '🏆群组' },
  { code: 'video', label: '🏆视频' },
];
const HOME_SEGMENTS = HOME_TABS.map((t) => t.code);

const RANK_TITLES = {
  channel: '🏆 频道排行榜',
  group: '🏆 群组排行榜',
  video: '🏆 视频排行榜',
  new: '⭐ 新秀排行榜',
};

const SEARCH_CHIPS = [
  { code: 'all', label: '全部' },
  { code: 'channel', label: '频道' },
  { code: 'group', label: '群组' },
  { code: 'video', label: '视频' },
  { code: 'photo', label: '图片' },
  { code: 'audio', label: '音乐' },
  { code: 'post', label: '消息' },
  { code: 'bot', label: '机器人' },
  { code: 'file', label: '文件' },
];

const VIDEO_FILTERS = [
  { code: 'all', label: '不限' },
  { code: 'long', label: '长片 >15分钟' },
  { code: 'hd', label: '高清' },
  { code: 'sub', label: '中字' },
];

const DISCOVER_CATEGORIES = [
  { icon: '🔍', name: '同城交友', keywords: ['同城交友', '同城群', '附近交友', '交友群', '同城约'] },
  { icon: '🔞', name: '成人内容', keywords: ['成人内容', '18+', '成人视频', '福利资源', '成人频道'] },
  { icon: '🧩', name: '兴趣社区', keywords: ['兴趣社区', '兴趣群', '爱好者', '同好', '交流群'] },
  { icon: '🍉', name: '新闻吃瓜', keywords: ['新闻吃瓜', '吃瓜', '爆料', '热搜', '资讯'] },
  { icon: '🎵', name: '音乐分享', keywords: ['音乐分享', '无损音乐', '音乐', '歌单', 'MV'] },
  { icon: '🎬', name: '影视资源', keywords: ['影视资源', '高清电影', '电影', '电视剧', '中字'] },
  { icon: '₿', name: '币圈区块链', keywords: ['币圈区块链', 'Web3', '比特币', '以太坊', '链上'] },
  { icon: '💻', name: '编程开发', keywords: ['编程开发', 'Rust', 'Python', '编程', '开源'] },
  { icon: '📌', name: '招聘求职', keywords: ['招聘求职', '招聘', '求职', '兼职', '远程工作'] },
  { icon: '🎮', name: '游戏娱乐', keywords: ['游戏娱乐', '游戏', '手游', 'Steam', '开黑'] },
  { icon: '🌐', name: '科学上网', keywords: ['科学上网', '节点', '代理', '机场', 'VPN'] },
  { icon: '🚀', name: '科技前沿', keywords: ['科技前沿', 'AI', '科技', '数码', '前沿'] },
  { icon: '💰', name: '金融投资', keywords: ['金融投资', '股票', '外汇', '投资', '量化'] },
  { icon: '✨', name: '二次元动漫', keywords: ['二次元动漫', '二次元', '动漫', '番剧', '漫画'] },
  { icon: '📖', name: '小说阅读', keywords: ['小说阅读', '小说', '网文', '言情', '玄幻'] },
  { icon: '📺', name: '主播直播', keywords: ['主播直播', '直播', '主播', '才艺', 'PK'] },
  { icon: '🤖', name: '人工智能', keywords: ['人工智能', 'AI', '大模型', 'ChatGPT', 'DeepSeek'] },
  { icon: '🏛️', name: '政治时事', keywords: ['政治时事', '时事', '国际', '评论', '新闻'] },
  { icon: '🛍️', name: '电商好物', keywords: ['电商好物', '电商', '优惠', '好物', '折扣'] },
  { icon: '🧰', name: '软件工具', keywords: ['软件工具', '软件', '工具', '插件', '开源软件'] },
  { icon: '🎓', name: '教育学习', keywords: ['教育学习', '学习', '课程', '考研', '英语'] },
  { icon: '🏃', name: '健康运动', keywords: ['健康运动', '健身', '跑步', '运动', '养生'] },
  { icon: '🍜', name: '美食旅行', keywords: ['美食旅行', '美食', '旅行', '探店', '攻略'] },
  { icon: '🎨', name: '设计创意', keywords: ['设计创意', '设计', '创意', 'UI', 'PS'] },
  { icon: '❤️', name: '情感交流', keywords: ['情感交流', '情感', '恋爱', '树洞', '倾诉'] },
  { icon: '📦', name: '资源分享', keywords: ['资源分享', '资源', '网盘', '合集', '分享'] },
  { icon: '🤖', name: '机器人', keywords: ['机器人', 'Bot', 'TG机器人', '自动化', '脚本'] },
];

const KIND_LABELS = {
  channel: '频道', group: '群组', video: '视频', photo: '图片', audio: '音乐',
  post: '消息', bot: '机器人', file: '文件', article: '文章', sticker: '贴纸',
};

function freshSearch() {
  return { chip: 'all', sort: 'rel', minor: false, videoFilter: 'all', page: 1, data: null, record: true, filtersOpen: false };
}

function loadFlag(key) {
  try { return localStorage.getItem(key) === '1'; } catch (_) { return false; }
}
function saveFlag(key, val) {
  try { localStorage.setItem(key, val ? '1' : '0'); } catch (_) { /* private mode */ }
}
function loadRecentQueries() {
  try {
    const raw = localStorage.getItem('sousou_recent_queries');
    const arr = JSON.parse(raw || '[]');
    return Array.isArray(arr) ? arr.filter((x) => typeof x === 'string').slice(0, 10) : [];
  } catch (_) { return []; }
}
function rememberQuery(q) {
  try {
    const list = [q, ...loadRecentQueries().filter((x) => x !== q)].slice(0, 10);
    localStorage.setItem('sousou_recent_queries', JSON.stringify(list));
    state.recent = list;
  } catch (_) { /* ignore */ }
}

const state = {
  nav: 'search',        // search | discover | groups | me
  segment: 'hot',       // hot | channel | group | video | new（content 为创作者动态兼容入口）
  hotWindow: 'today',   // today | yesterday | 3d | 7d | month (default: 今天)
  hotAll: false,        // 成人热点 click switches to the 全部热点 menu
  hotMenuOpen: false,   // hot time-window dropdown
  query: '',            // active search query; empty = home view
  hot: { window: null, data: null },
  search: freshSearch(),
  hotSeq: 0,
  feedSeq: 0,
  reqSeq: 0,
  discover: null,
  groups: { tab: 'all', issue: 'all', data: null },
  me: {
    loaded: false,
    page: 'main',        // main | marketing | bills | recharge | recharge_usdt | invite | growth | report | recall
    walletResp: null,
    groupsCount: 0,
    mine: [],
    metrics: null,
    bot: '',
    rechargeBack: 'main',
    showBalance: true,
    assetOpen: false,
    digest: loadFlag('sousou_daily_digest'),
    weeklyReport: (() => { try { return localStorage.getItem('sousou_weekly_report') !== '0'; } catch (_) { return true; } })(),
  },
  recent: loadRecentQueries(),
};

function fmtCount(n) {
  const v = Number(n) || 0;
  if (v >= 100000000) return `${(v / 100000000).toFixed(1).replace(/\.0$/, '')}亿`;
  if (v >= 10000) return `${(v / 10000).toFixed(1).replace(/\.0$/, '')}万`;
  if (v >= 1000) return `${(v / 1000).toFixed(1).replace(/\.0$/, '')}K`;
  return String(v);
}

function usdt(cents) {
  const v = (Number(cents || 0)) / 100;
  return Number.isInteger(v) ? String(v) : v.toFixed(2);
}

function fmtRelative(iso) {
  if (!iso) return '';
  const t = Date.parse(iso);
  if (!Number.isFinite(t)) return '';
  const diff = Math.max(0, Date.now() - t);
  const min = Math.floor(diff / 60000);
  if (min < 1) return '刚刚';
  if (min < 60) return `${min}分钟前`;
  const hours = Math.floor(min / 60);
  if (hours < 24) return `${hours}小时前`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `${days}天前`;
  const months = Math.floor(days / 30);
  if (months < 12) return `${months}个月前`;
  return `${Math.floor(months / 12)}年前`;
}

function tgUser() {
  try {
    return (tg && tg.initDataUnsafe && tg.initDataUnsafe.user) || null;
  } catch (_) {
    return null;
  }
}

function h(tag, props, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k === 'class') el.className = v;
    else if (k === 'text') el.textContent = v;
    else if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2), v);
    else el.setAttribute(k, v === true ? '' : String(v));
  }
  for (const c of children.flat()) {
    if (c == null || c === false) continue;
    el.append(c instanceof Node ? c : String(c));
  }
  return el;
}

function safeUrl(raw) {
  try {
    const u = new URL(String(raw), location.origin);
    return u.protocol === 'https:' || u.protocol === 'http:' ? u.href : null;
  } catch {
    return null;
  }
}

function openLink(raw) {
  const url = safeUrl(raw);
  if (!url) return;
  if (tg && tg.openTelegramLink && url.startsWith('https://t.me/')) tg.openTelegramLink(url);
  else if (tg && tg.openLink) tg.openLink(url);
  else window.open(url, '_blank', 'noopener');
}

async function api(path, options = {}) {
  const res = await fetch(path, {
    ...options,
    headers: { 'Content-Type': 'application/json', 'X-Telegram-Init-Data': initData, ...(options.headers || {}) },
  });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

function fmtDur(secs) {
  if (!secs) return '';
  const hh = Math.floor(secs / 3600);
  const mm = Math.floor((secs % 3600) / 60);
  const ss = secs % 60;
  const p = (n) => String(n).padStart(2, '0');
  return hh > 0 ? `${p(hh)}:${p(mm)}:${p(ss)}` : `${p(mm)}:${p(ss)}`;
}

function fmtSize(bytes) {
  if (!bytes) return '';
  if (bytes >= 1073741824) return `${(bytes / 1073741824).toFixed(2)} GB`;
  if (bytes >= 1048576) return `${(bytes / 1048576).toFixed(1)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

function money(cents) {
  return `$${(Number(cents || 0) / 100).toFixed(2)}`;
}

function notify(message) {
  if (tg && tg.showAlert) tg.showAlert(message);
  else window.alert(message);
}

function loadingNode(text) {
  return h('div', { class: 'empty', text: text || '加载中…' });
}

function errorNode(text) {
  return h('div', { class: 'empty', text: text || '加载失败，请稍后重试' });
}

function likeButton(d) {
  let liked = false;
  const base = Number(d.clicks) || 0;
  const btn = h('button', { type: 'button', class: 'act-btn', 'aria-pressed': 'false', text: `❤️ ${base}` });
  btn.addEventListener('click', async () => {
    if (liked) return;
    if (!initData) {
      if (tg && tg.showAlert) tg.showAlert('请在 Telegram 里打开后再点赞');
      return;
    }
    liked = true;
    btn.classList.add('liked');
    btn.setAttribute('aria-pressed', 'true');
    btn.textContent = `❤️ ${base + 1}`;
    try {
      await api('/api/feed/like', { method: 'POST', body: JSON.stringify({ doc_id: d.doc_id, doc_kind: d.doc_kind }) });
    } catch {
      liked = false;
      btn.classList.remove('liked');
      btn.setAttribute('aria-pressed', 'false');
      btn.textContent = `❤️ ${base}`;
    }
  });
  return btn;
}

function promotedPost(p) {
  const href = safeUrl(p.target_url);
  return h('article', { class: 'post' },
    h('div', { class: 'post-head' },
      h('div', { class: 'author' }, h('span', { text: `📢 ${p.advertiser || '推广'}` })),
      h('span', { class: 'promoted-tag', text: '推广 Promoted' })),
    h('div', { class: 'post-title', text: p.title || '' }),
    href ? h('div', { class: 'actions' },
      h('button', { type: 'button', class: 'act-btn open-tg', text: '👉 立即查看详情 ↗', onclick: () => openLink(p.target_url) })) : null);
}

function videoHitCard(hit) {
  const d = hit.document || {};
  const m = d.media_meta || {};
  const dur = fmtDur(m.duration_secs);
  const meta = fmtRelative(d.published_at) || (d.peer_title || '');
  const favKey = `sousou_fav_${d.doc_id || ''}`;
  let fav = loadFlag(favKey);
  const favBtn = h('button', { type: 'button', class: `v-act${fav ? ' on' : ''}`, text: fav ? '★ 已收藏' : '☆ 收藏' });
  favBtn.addEventListener('click', () => {
    fav = !fav;
    saveFlag(favKey, fav);
    favBtn.classList.toggle('on', fav);
    favBtn.textContent = fav ? '★ 已收藏' : '☆ 收藏';
  });
  const shareBtn = h('button', {
    type: 'button', class: 'v-act', text: '↗ 分享',
    onclick: () => {
      if (!d.url) return;
      openLink(`https://t.me/share/url?url=${encodeURIComponent(d.url)}&text=${encodeURIComponent(d.title || '')}`);
    },
  });
  return h('article', { class: 'video-card' },
    h('div', { class: 'v-badges' },
      h('span', { class: 'v-pill', text: '▶ 视频' }),
      dur ? h('span', { class: 'v-pill dur', text: `⏱ ${dur}` }) : null),
    h('button', { type: 'button', class: 'v-title', onclick: () => openLink(d.url) },
      h('span', { text: d.title || d.peer_title || '未命名视频' }),
      h('span', { class: 'v-open', text: '↗' })),
    h('div', { class: 'v-foot' },
      h('span', { class: 'v-meta', text: meta }),
      h('div', { class: 'v-acts' }, shareBtn, favBtn)));
}

function hitPost(hit) {
  const d = hit.document || {};
  if (d.doc_kind === 'video') return videoHitCard(hit);
  const open = h('button', { type: 'button', class: 'open-tg act-btn', text: '原帖 ↗', onclick: () => openLink(d.url) });
  const kindLabel = KIND_LABELS[d.doc_kind] || d.doc_kind || '';

  return h('article', { class: 'post' },
    h('div', { class: 'post-head' },
      h('div', { class: 'author' },
        h('span', { text: d.peer_title || d.peer_username || '未知来源' }),
        kindLabel ? h('span', { class: 'kind-pill', text: kindLabel }) : null,
        Number(hit.peer_tgcred) > 0
          ? h('span', { class: 'verified', title: 'TGCred 权威度', text: `✔ ${Number(hit.peer_tgcred).toFixed(2)}` })
          : null,
        d.peer_username ? h('span', { class: 'handle', text: `@${d.peer_username}` }) : null),
      open),
    h('div', { class: 'post-title', text: d.title || '' }),
    d.body ? h('div', { class: 'post-body', text: d.body }) : null,
    h('div', { class: 'actions' },
      likeButton(d),
      h('span', { class: 'act-btn', text: `🔁 ${Number(d.forwards) || 0}` }),
      h('span', { text: `👁 ${Number(d.views) || 0}` })));
}

// ---------------------------------------------------------------------------
// 顶部搜索框 / 分类胶囊 / 底部导航
// ---------------------------------------------------------------------------

function syncSearchClear() {
  const box = document.getElementById('q-box');
  const clearBtn = document.getElementById('search-clear');
  const searchBtn = document.getElementById('search-btn');
  if (!box || !clearBtn || !searchBtn) return;
  // 输入阶段仍显示「搜索」；只有本次搜索已执行并返回结果后，才把「搜索」换成 ×。
  const showClear = state.nav === 'search'
    && !!state.query
    && box.value === state.query
    && !!state.search.data;
  clearBtn.classList.toggle('hidden', !showClear);
  searchBtn.classList.toggle('hidden', showClear);
}

function syncHomeTabs() {
  const tabs = document.getElementById('home-segments');
  if (tabs) {
    tabs.classList.toggle('hidden', !(state.nav === 'search' && !state.query));
  }
  for (const b of document.querySelectorAll('#home-segments .home-tab')) {
    const on = b.dataset.seg === state.segment;
    b.classList.toggle('active', on);
    b.setAttribute('aria-selected', String(on));
  }
}

function updateChrome() {
  syncSearchClear();
  const top = document.getElementById('top');
  if (top) top.classList.toggle('hidden', state.nav !== 'search');
  document.body.classList.toggle('discover-lock', state.nav === 'discover');
  document.body.classList.toggle('home-lock', state.nav === 'search' && !state.query && HOME_SEGMENTS.includes(state.segment));
  syncHomeTabs();
  for (const b of document.querySelectorAll('#bottom-nav .nav-item')) {
    b.classList.toggle('active', b.dataset.nav === state.nav);
  }
}

function renderHome() {
  updateChrome();
  if (state.nav !== 'search') return;
  if (state.query) { fetchSearch(); return; }
  if (state.segment === 'hot') { loadHot(false); return; }
  if (HOME_SEGMENTS.includes(state.segment)) { renderRanking(state.segment); return; }
  loadSegment(state.segment);
}

function switchNav(next) {
  if (!next) return;
  state.nav = next;
  state.query = '';
  state.search = freshSearch();
  state.hotSeq++;
  state.feedSeq++;
  state.reqSeq++;
  state.hotMenuOpen = false;
  if (next === 'search') state.segment = 'hot';
  const input = document.getElementById('q-box');
  if (input) input.value = '';
  window.scrollTo({ top: 0 });
  if (next === 'search') renderHome();
  else if (next === 'discover') { updateChrome(); loadDiscover(); }
  else if (next === 'groups') { updateChrome(); loadGroups(); }
  else { state.me.page = 'main'; updateChrome(); loadMe(); }
}

function openSegment(seg) {
  state.nav = 'search';
  state.query = '';
  state.segment = seg;
  state.search = freshSearch();
  state.hotSeq++;
  state.feedSeq++;
  state.reqSeq++;
  state.hotMenuOpen = false;
  const input = document.getElementById('q-box');
  if (input) input.value = '';
  window.scrollTo({ top: 0 });
  renderHome();
}

// ---------------------------------------------------------------------------
// 搜索首页：🔥 正在发生 (5 个时间窗：今天/近三天/近七天/近一月/近三月)
// ---------------------------------------------------------------------------

async function loadHot(force) {
  const view = document.getElementById('view');
  const seq = ++state.hotSeq;
  if (!force && state.hot.data && state.hot.window === state.hotWindow) {
    renderHot();
    return;
  }
  view.replaceChildren(loadingNode('加载热点…'));
  try {
    const r = await api(`/api/hot-keywords?window=${encodeURIComponent(state.hotWindow)}&limit=50`);
    if (seq !== state.hotSeq) return;
    state.hot = { window: state.hotWindow, data: r };
  } catch {
    if (seq !== state.hotSeq) return;
    view.replaceChildren(errorNode('热点加载失败，请稍后重试'));
    return;
  }
  if (state.nav !== 'search' || state.query || state.segment !== 'hot') return;
  renderHot();
}

function windowFilterNode(rerender, onSelect) {
  const winLabel = (DEFAULT_WINDOWS.find((w) => w.code === state.hotWindow) || DEFAULT_WINDOWS[0]).label;
  return h('div', { class: 'hot-filter-wrap' },
    state.hotMenuOpen ? h('div', {
      class: 'hot-filter-backdrop',
      onclick: () => { state.hotMenuOpen = false; rerender(); },
    }) : null,
    h('button', {
      type: 'button',
      class: `hot-filter-btn${state.hotMenuOpen ? ' open' : ''}`,
      'aria-haspopup': 'listbox',
      'aria-expanded': String(!!state.hotMenuOpen),
      'aria-label': `时间筛选：${winLabel}`,
      onclick: () => { state.hotMenuOpen = !state.hotMenuOpen; rerender(); },
    },
      h('span', { text: winLabel }),
      h('span', { class: 'hot-filter-caret', text: state.hotMenuOpen ? '▴' : '▾' })),
    state.hotMenuOpen ? h('div', { class: 'hot-filter-menu', role: 'listbox', 'aria-label': '时间筛选' },
      ...DEFAULT_WINDOWS.map((w) => h('button', {
        type: 'button',
        class: `hot-filter-item${state.hotWindow === w.code ? ' active' : ''}`,
        role: 'option',
        'aria-selected': String(state.hotWindow === w.code),
        text: w.label,
        onclick: () => {
          state.hotMenuOpen = false;
          if (state.hotWindow === w.code) { rerender(); return; }
          onSelect(w.code);
        },
      }))) : null);
}

function renderHot() {
  const view = document.getElementById('view');
  const data = (state.hot.data && state.hot.data.window === state.hotWindow) ? state.hot.data : null;
  if (!data) { loadHot(true); return; }

  const all = Array.isArray(data.keywords) ? data.keywords : [];

  const list = h('div', { class: 'hot-list' });
  if (!all.length) {
    list.append(h('div', { class: 'empty', text: '该时间窗还没有搜索热点。' }));
  } else {
    all.forEach((item, idx) => {
      const badges = [];
      if (item.trend === 'up') badges.push(h('span', { class: 'trend up', text: '升' }));
      else if (item.trend === 'new') badges.push(h('span', { class: 'trend new', text: '新' }));
      else if (item.trend === 'hot') badges.push(h('span', { class: 'trend hot', text: '热' }));
      const rank = idx + 1;
      list.append(h('button', {
        type: 'button',
        class: 'hot-row',
        onclick: () => runSearch(String(item.keyword || '')),
      },
        h('span', { class: `rank-badge${rank <= 3 ? ' top' : ''}`, text: String(rank) }),
        h('span', { class: 'hot-kw', text: String(item.keyword || '') }),
        ...badges,
        h('span', { class: 'chev', text: '›' })));
    });
  }

  const filter = windowFilterNode(renderHot, (code) => { state.hotWindow = code; loadHot(true); });

  view.replaceChildren(h('section', { class: 'card' },
    h('div', { class: 'card-head hot-head' },
      h('div', { class: 'hot-head-title' },
        h('div', { class: 'card-title', text: '🔥 正在发生' })),
      h('div', { class: 'hot-head-right' }, filter)),
    list));
}

function renderRanking(seg) {
  const view = document.getElementById('view');
  const title = RANK_TITLES[seg] || '🏆 排行榜';
  const filter = windowFilterNode(() => renderRanking(seg), (code) => { state.hotWindow = code; renderRanking(seg); });
  view.replaceChildren(h('section', { class: 'card rank-card' },
    h('div', { class: 'card-head hot-head' },
      h('div', { class: 'hot-head-title' },
        h('div', { class: 'card-title', text: title })),
      h('div', { class: 'hot-head-right' }, filter)),
    h('div', { class: 'hot-list rank-list' },
      h('div', { class: 'rank-empty' },
        h('div', { class: 'empty', text: '暂无达标榜单数据' })))));
}

// ---------------------------------------------------------------------------
// 首页分类胶囊 (视频 / 群组 / 频道 / 内容) -> 对应分支的实时收录结果
// ---------------------------------------------------------------------------

async function loadSegment(seg) {
  const view = document.getElementById('view');
  const seq = ++state.feedSeq;
  view.replaceChildren(loadingNode('加载中…'));
  try {
    const r = await api(`/api/feed?tab=${encodeURIComponent(seg)}`);
    if (seq !== state.feedSeq) return;
    if (state.nav !== 'search' || state.query || state.segment !== seg) return;
    renderFeed(r.items || [], r.promoted, SEG_LABELS[seg] || seg);
  } catch {
    if (seq !== state.feedSeq) return;
    view.replaceChildren(errorNode('加载失败，请稍后重试'));
  }
}

function renderFeed(items, promoted, label) {
  const view = document.getElementById('view');
  const nodes = [
    h('div', { class: 'section-head' },
      h('div', { class: 'card-title', text: `🔥 ${label}热点` }),
      h('div', { class: 'card-sub', text: `共 ${items.length} 条` })),
  ];
  if (promoted) nodes.push(promotedPost(promoted));
  if (!items.length) nodes.push(h('div', { class: 'empty', text: '暂时没有可展示的内容，直接搜索关键词试试。' }));
  else nodes.push(...items.map(hitPost));
  view.replaceChildren(...nodes);
}

// ---------------------------------------------------------------------------
// 搜索结果页：综合 + 8 类筛选 (频道/群组/视频/图片/音乐/消息/机器人/文件)
//              + 综合/最新 + 未成年过滤 + 翻页
// ---------------------------------------------------------------------------

async function runSearch(rawQuery) {
  const q = String(rawQuery || '').trim();
  if (!q) {
    await goHome();
    return;
  }
  rememberQuery(q);
  state.nav = 'search';
  state.query = q;
  state.search = freshSearch();
  const input = document.getElementById('q-box');
  if (input) input.value = q;
  updateChrome();
  window.scrollTo({ top: 0 });
  state.reqSeq++;
  document.getElementById('view').replaceChildren(loadingNode('搜索中…'));
  await fetchSearch();
}

async function goHome() {
  state.nav = 'search';
  state.query = '';
  state.search = freshSearch();
  state.reqSeq++;
  const input = document.getElementById('q-box');
  if (input) input.value = '';
  window.scrollTo({ top: 0 });
  renderHome();
}

function buildSearchPayload() {
  const s = state.search;
  const payload = {
    query: state.query,
    bot_profile: 'full_access',
    sort: s.sort,
    page: s.page,
    page_size: 12,
    minor_filter: !!s.minor,
    record_search: !!s.record,
  };
  if (s.chip === 'channel') payload.branch = 'channel';
  else if (s.chip === 'group') payload.branch = 'group';
  else if (s.chip && s.chip !== 'all') payload.facets = { kind: s.chip };
  if (s.videoFilter && s.videoFilter !== 'all') payload.video_filter = s.videoFilter;
  return payload;
}

async function fetchSearch() {
  const view = document.getElementById('view');
  const seq = ++state.reqSeq;
  try {
    const data = await api('/api/search/explain', { method: 'POST', body: JSON.stringify(buildSearchPayload()) });
    if (seq !== state.reqSeq) return;
    state.search.data = data;
    state.search.record = false;
    renderSearchResults(data);
  } catch {
    if (seq !== state.reqSeq) return;
    view.replaceChildren(errorNode('搜索失败，请稍后重试'));
  }
}

function rerunSearch(mutator) {
  const s = state.search;
  mutator(s);
  s.page = 1;
  s.data = null;
  s.record = false;
  state.reqSeq++;
  document.getElementById('view').replaceChildren(loadingNode('搜索中…'));
  fetchSearch();
}

function renderSearchResults(data) {
  const view = document.getElementById('view');
  const s = state.search;
  syncSearchClear();
  const nodes = [];

  const chipBar = h('div', { class: 'chip-bar' });
  const chips = h('div', { class: 'chips', role: 'tablist', 'aria-label': '结果分类' });
  for (const c of SEARCH_CHIPS) {
    const on = (s.chip || 'all') === c.code;
    chips.append(h('button', {
      type: 'button',
      class: `chip${on ? ' active' : ''}`,
      'aria-selected': String(on),
      text: c.label,
      onclick: () => {
        if (s.chip === c.code) return;
        rerunSearch((x) => { x.chip = c.code; x.videoFilter = 'all'; });
      },
    }));
  }
  chipBar.append(chips);

  const nextSortIsNew = s.sort !== 'new';
  const sortBtn = h('button', {
    type: 'button',
    class: 'chip-sort',
    title: nextSortIsNew ? '切换到最新' : '切换到综合',
    onclick: () => rerunSearch((x) => { x.sort = x.sort === 'new' ? 'rel' : 'new'; }),
  },
    h('span', { class: 'chip-sort-ic', text: nextSortIsNew ? '🆕' : '♻️' }),
    h('span', { text: nextSortIsNew ? '最新' : '综合' }));

  const minorBtn = h('button', {
    type: 'button',
    class: `chip-minor${s.minor ? ' active' : ''}`,
    'aria-pressed': String(!!s.minor),
    'aria-label': '过滤未成年内容',
    title: '过滤未成年内容',
    onclick: () => rerunSearch((x) => { x.minor = !x.minor; }),
  },
    h('span', { class: 'chip-minor-ic', text: '🔞' }),
    h('span', { text: '过滤' }));

  chipBar.append(h('div', { class: 'chip-fixed' }, sortBtn, minorBtn));
  nodes.push(chipBar);

  // 视频分类：规格选项直接平铺在分类行下方（无标题、无折叠、无重置）
  if (s.chip === 'video') {
    const vRow = h('div', { class: 'video-filter-row', role: 'group', 'aria-label': '视频规格' });
    for (const f of VIDEO_FILTERS) {
      const on = (s.videoFilter || 'all') === f.code;
      vRow.append(h('button', {
        type: 'button',
        class: `filter-opt${on ? ' active' : ''}`,
        'aria-pressed': String(on),
        text: f.label,
        onclick: () => {
          if ((s.videoFilter || 'all') === f.code) return;
          rerunSearch((x) => { x.videoFilter = f.code; });
        },
      }));
    }
    nodes.push(vRow);
  }

  if (data.top_ad) nodes.push(promotedPost(data.top_ad));

  const hits = data.hits || [];
  if (!hits.length) {
    nodes.push(h('div', { class: 'empty results-empty', text: '没有找到相关结果，换个关键词或分类试试' }));
  } else {
    nodes.push(...hits.map(hitPost));
  }

  const page = Number(data.page) || 1;
  const hasNext = !!data.has_next_page;
  if (page > 1 || hasNext) {
    nodes.push(h('div', { class: 'pager' },
      h('button', {
        type: 'button',
        class: 'pager-btn',
        disabled: page <= 1,
        text: '‹ 上一页',
        onclick: () => {
          if (s.page <= 1) return;
          s.page -= 1;
          s.data = null;
          s.record = false;
          state.reqSeq++;
          document.getElementById('view').replaceChildren(loadingNode('搜索中…'));
          fetchSearch().then(() => window.scrollTo({ top: 0 }));
        },
      }),
      h('span', { class: 'pager-info', text: `第 ${page} 页` }),
      h('button', {
        type: 'button',
        class: 'pager-btn',
        disabled: !hasNext,
        text: '下一页 ›',
        onclick: () => {
          if (!hasNext) return;
          s.page += 1;
          s.data = null;
          s.record = false;
          state.reqSeq++;
          document.getElementById('view').replaceChildren(loadingNode('搜索中…'));
          fetchSearch().then(() => window.scrollTo({ top: 0 }));
        },
      })));
  }

  view.replaceChildren(...nodes);
}

// ---------------------------------------------------------------------------
// 发现页：信息地图 + 领域热门词浏览器
// ---------------------------------------------------------------------------

async function loadDiscover() {
  const view = document.getElementById('view');
  view.replaceChildren(loadingNode('加载发现…'));
  let rankings = [];
  let dims = {};
  let menu = {};
  try {
    const [r1, r2, r3] = await Promise.all([
      api('/api/rankings').catch(() => ({ rankings: [] })),
      api('/api/dimensions').catch(() => ({ categories: [], facets: [], quick_filters: [] })),
      api('/api/menu').catch(() => ({ menu_items: [], bot_username: null })),
    ]);
    rankings = (r1 && r1.rankings) || [];
    dims = r2 || {};
    menu = r3 || {};
  } catch (_) {
    rankings = [];
    dims = {};
    menu = {};
  }
  if (state.nav !== 'discover') return;
  const prevSelected = state.discover && Number.isFinite(Number(state.discover.selected))
    ? Number(state.discover.selected)
    : 0;
  state.discover = { rankings, dims, menu, selected: prevSelected };
  renderDiscover();
}

function renderDiscover() {
  const view = document.getElementById('view');
  const d = state.discover || { rankings: [], dims: {}, menu: {} };
  const rankings = Array.isArray(d.rankings) ? d.rankings : [];
  const cats = (d.dims && Array.isArray(d.dims.categories))
    ? d.dims.categories.filter((c) => c && c.enabled !== false)
    : [];
  const bot = d.menu && d.menu.bot_username ? String(d.menu.bot_username).replace(/^@/, '') : '';
  const nodes = [];

  // 1) 信息地图 hero（置顶）
  nodes.push(h('button', {
    type: 'button', class: 'disc-hero',
    onclick: () => { state.segment = 'hot'; goHome(); },
  },
    h('div', {},
      h('div', { class: 'disc-hero-title', text: '信息地图' }),
      h('div', { class: 'disc-hero-sub', text: '在此发现更多热门线索' })),
    h('div', { class: 'disc-hero-art', text: '🗺️' })));

  // 2) 群组分类浏览器：左侧胶囊导航 + 右侧该领域热门词
  const catCount = DISCOVER_CATEGORIES.length;
  const selIdx = Math.min(Math.max(Number(d.selected) || 0, 0), catCount - 1);
  const selCat = DISCOVER_CATEGORIES[selIdx];
  const nav = h('div', { class: 'disc-nav', id: 'disc-nav', role: 'tablist', 'aria-label': '群组分类' });
  DISCOVER_CATEGORIES.forEach((cat, i) => {
    const on = i === selIdx;
    nav.append(h('button', {
      type: 'button',
      class: `disc-cat-pill${on ? ' active' : ''}`,
      role: 'tab',
      'aria-selected': String(on),
      title: cat.name,
      onclick: () => {
        if (on) return;
        const scroller = document.getElementById('disc-nav');
        const top = scroller ? scroller.scrollTop : 0;
        state.discover = Object.assign({}, d, { selected: i });
        renderDiscover();
        const next = document.getElementById('disc-nav');
        if (next) next.scrollTop = top;
      },
    },
      h('span', { class: 'disc-cat-ic', text: cat.icon }),
      h('span', { class: 'disc-cat-label', text: cat.name })));
  });

  const kwList = h('div', { class: 'disc-kw-list' });
  selCat.keywords.forEach((kw, i) => {
    kwList.append(h('button', {
      type: 'button',
      class: 'disc-kw-row',
      onclick: () => runSearch(kw),
    },
      h('span', { class: `rank-badge${i < 3 ? ' top' : ''}`, text: String(i + 1) }),
      h('span', { class: 'disc-kw-text', text: kw }),
      h('span', { class: 'disc-kw-go', text: '搜索 ›' })));
  });

  const browserMain = h('div', { class: 'disc-browser-main' }, kwList);
  nodes.push(h('section', { class: 'disc-browser' }, nav, browserMain));

  view.replaceChildren(...nodes);
}

function discoverExtraNodes(data) {
  const d = state.discover || {};
  const rankings = Array.isArray(data.rankings) ? data.rankings : (Array.isArray(d.rankings) ? d.rankings : []);
  const cats = (data.dims && Array.isArray(data.dims.categories))
    ? data.dims.categories.filter((c) => c && c.enabled !== false)
    : [];
  const nodes = [];

  // 5) 群频道榜（有快照时展示）
  let hasRanking = false;
  const rankingNodes = [];
  for (const r of rankings) {
    const def = (r && r.def) || {};
    const items = (r && r.snapshot && Array.isArray(r.snapshot.items)) ? r.snapshot.items : [];
    if (!items.length) continue;
    hasRanking = true;
    const list = h('div', { class: 'hot-list' });
    for (const it of items.slice(0, 10)) {
      const title = String(it.title || it.username || '');
      const subParts = [];
      if (it.username) subParts.push(`@${it.username}`);
      if (it.member_count) subParts.push(`${fmtCount(it.member_count)} 人`);
      if (it.avg_views) subParts.push(`均阅 ${Math.round(Number(it.avg_views))}`);
      list.append(h('button', {
        type: 'button', class: 'rank-item',
        onclick: () => runSearch(title || String(it.username || '')),
      },
        h('span', { class: 'rank-badge top', text: String(it.rank || '') }),
        h('span', { class: 'rank-meta' },
          h('div', { class: 'rank-title', text: title || '未知' }),
          h('div', { class: 'rank-sub', text: subParts.join(' · ') })),
        h('span', { class: 'chev', text: '›' })));
    }
    rankingNodes.push(h('section', { class: 'card' },
      h('div', { class: 'card-head' }, h('div', {},
        h('div', { class: 'card-title', text: `🏆 ${def.title || '榜单'}` }),
        h('div', { class: 'card-sub', text: String(def.metric || '') }))),
      list));
  }
  if (hasRanking) {
    nodes.push(h('div', { class: 'disc-section-head', id: 'discover-rankings' },
      h('div', { class: 'disc-section-title', text: '群频道榜' })));
    nodes.push(...rankingNodes);
  } else {
    nodes.push(h('div', { class: 'disc-section-head hidden', id: 'discover-rankings' }));
  }

  // 6) 分类
  if (cats.length) {
    nodes.push(h('div', { class: 'disc-section-head' }, h('div', { class: 'disc-section-title', text: '发现分类' })));
    const wrap = h('div', { class: 'cat-wrap', style: 'padding: 0 16px 14px;' });
    for (const c of cats.slice(0, 30)) {
      const name = String(c.name || c.slug || '');
      wrap.append(h('button', { type: 'button', class: 'cat-chip', text: name, onclick: () => runSearch(name) }));
    }
    nodes.push(wrap);
  }


  return nodes;
}

// ---------------------------------------------------------------------------
// 管理页：全部/群组/频道 + 事项筛选 + 我的群组与频道 + 添加新的群频道 + 发现页迁入组件
// ---------------------------------------------------------------------------

async function loadGroups() {
  const view = document.getElementById('view');
  view.replaceChildren(loadingNode('加载管理…'));
  let bot = '';
  let groups = [];
  let authenticated = false;
  let rankings = [];
  let dims = {};
  let menu = {};
  try {
    const [r1, r2, r3, mine] = await Promise.all([
      api('/api/rankings').catch(() => ({ rankings: [] })),
      api('/api/dimensions').catch(() => ({ categories: [], facets: [], quick_filters: [] })),
      api('/api/menu').catch(() => ({ menu_items: [], bot_username: null })),
      api('/api/groups/mine').catch(() => ({ authenticated: false, groups: [] })),
    ]);
    rankings = (r1 && r1.rankings) || [];
    dims = r2 || {};
    menu = r3 || {};
    if (menu && menu.bot_username) bot = String(menu.bot_username).replace(/^@/, '');
    if (mine && Array.isArray(mine.groups)) groups = mine.groups;
    authenticated = !!(mine && mine.authenticated);
  } catch (_) { /* keep empty */ }
  if (state.nav !== 'groups') return;
  state.groups.data = { bot, groups, authenticated, rankings, dims, menu };
  state.me.groupsCount = groups.length;
  renderGroups();
}

function renderGroups() {
  const view = document.getElementById('view');
  const g = state.groups;
  const data = g.data || { bot: '', groups: [], authenticated: false, rankings: [], dims: {}, menu: {} };
  const all = Array.isArray(data.groups)
    ? data.groups.map((x) => ({
      chatId: Number(x.chat_id) || 0,
      title: String(x.title || '未命名'),
      username: x.username ? String(x.username) : '',
      kind: x.kind === 'channel' ? 'channel' : 'group',
      members: Number(x.members) || 0,
      pending: Number(x.pending) || 0,
      optimizable: Number(x.optimizable) || 0,
      triggerMode: String(x.trigger_mode || ''),
    }))
    : [];
  const counts = {
    all: all.length,
    group: all.filter((x) => x.kind === 'group').length,
    channel: all.filter((x) => x.kind === 'channel').length,
    pending: all.reduce((n, x) => n + x.pending, 0),
    optimizable: all.reduce((n, x) => n + x.optimizable, 0),
  };
  const visible = all.filter((x) => {
    if (g.tab !== 'all' && x.kind !== g.tab) return false;
    if (g.issue === 'pending' && x.pending <= 0) return false;
    if (g.issue === 'optimizable' && x.optimizable <= 0) return false;
    return true;
  });

  const nodes = [];

  const tabs = h('div', { class: 'grp-tabs', role: 'tablist', 'aria-label': '群频道类型' });
  for (const [code, label, n] of [['all', '全部', counts.all], ['group', '群组', counts.group], ['channel', '频道', counts.channel]]) {
    tabs.append(h('button', {
      type: 'button',
      class: `grp-tab${g.tab === code ? ' active' : ''}`,
      'aria-selected': String(g.tab === code),
      text: `${label} ${n}`,
      onclick: () => { if (g.tab === code) return; g.tab = code; renderGroups(); },
    }));
  }
  nodes.push(tabs);

  const issues = h('div', { class: 'grp-issue-row' });
  issues.append(h('span', { class: 'grp-issue-label', text: '事项' }));
  for (const [code, label] of [['all', '不限'], ['pending', `待处理 ${counts.pending}`], ['optimizable', `可优化 ${counts.optimizable}`]]) {
    issues.append(h('button', {
      type: 'button',
      class: `grp-issue${g.issue === code ? ' active' : ''}`,
      text: label,
      onclick: () => { if (g.issue === code) return; g.issue = code; renderGroups(); },
    }));
  }
  nodes.push(issues);

  nodes.push(h('div', { class: 'grp-head' },
    h('div', { class: 'grp-head-title', text: '我的群组与频道' }),
    h('div', { class: 'grp-head-count', text: `共 ${visible.length} 个` })));

  const listCard = h('div', { class: 'grp-card' });
  if (!visible.length) {
    let msg;
    if (!data.authenticated) msg = '在 Telegram 中打开并授权后可查看你管理的群组与频道。';
    else if (!all.length) msg = '还没有管理的群组或频道，点击下方按钮把机器人拉进去。';
    else if (g.issue === 'pending') msg = '当前没有待处理的群频道事项。';
    else if (g.issue === 'optimizable') msg = '当前没有可优化的群频道。';
    else msg = '该分类下暂无群组或频道。';
    listCard.append(h('div', { class: 'empty', text: msg }));
  } else {
    for (const item of visible) {
      const initial = Array.from(item.title)[0] || '';
      const kindLabel = item.kind === 'channel' ? '频道' : '群组';
      const countText = item.members > 0
        ? ` · ${fmtCount(item.members)} ${item.kind === 'channel' ? '订阅者' : '成员'}`
        : '';
      const note = item.pending > 0 ? `${item.pending} 项待处理` : `${item.optimizable} 项可优化`;
      listCard.append(h('button', {
        type: 'button',
        class: 'grp-row',
        onclick: () => {
          if (item.username) openLink(`https://t.me/${item.username}`);
          else notify(`${item.title} · ${kindLabel}${item.triggerMode ? ` · ${item.triggerMode}` : ''}`);
        },
      },
        h('span', { class: 'grp-avatar', text: initial }),
        h('span', { class: 'grp-row-body' },
          h('div', { class: 'grp-row-title', text: item.title }),
          h('div', { class: 'grp-row-meta', text: `${kindLabel}${countText}` }),
          h('div', { class: 'grp-row-note', text: note })),
        h('span', { class: 'chev', text: '›' })));
    }
  }
  nodes.push(listCard);

  nodes.push(h('div', { class: 'grp-add-card' },
    h('div', { class: 'grp-add-title', text: '添加新的群频道' }),
    h('div', { class: 'grp-add-row' },
      h('button', {
        type: 'button', class: 'grp-add-btn primary', text: '添加到群组',
        onclick: () => {
          if (data.bot) openLink(`https://t.me/${data.bot}?startgroup=add`);
          else notify('请在 Telegram 中打开机器人后再添加到群组');
        },
      }),
      h('button', {
        type: 'button', class: 'grp-add-btn', text: '添加到频道',
        onclick: () => {
          if (data.bot) openLink(`https://t.me/${data.bot}?startchannel=add`);
          else notify('请在 Telegram 中打开机器人后再添加到频道');
        },
      }))));

  // 由发现页迁入：群频道榜 / 发现分类
  nodes.push(...discoverExtraNodes(data));

  view.replaceChildren(...nodes);
}

// ---------------------------------------------------------------------------
// 我的页：资料 + 账户总资产 + 个人工具 + 管理与活动 + 继续浏览 + 资产中心
// ---------------------------------------------------------------------------

async function loadMe() {
  const view = document.getElementById('view');
  view.replaceChildren(loadingNode('加载中…'));
  let walletResp = null;
  let mineGroups = [];
  let metrics = null;
  let bot = '';
  try {
    const [mine, wallet, met, menu] = await Promise.all([
      api('/api/groups/mine').catch(() => null),
      initData ? api('/api/payments/webapp/wallet').catch(() => null) : Promise.resolve(null),
      api('/api/metrics').catch(() => null),
      api('/api/menu').catch(() => null),
    ]);
    if (mine && Array.isArray(mine.groups)) mineGroups = mine.groups;
    walletResp = wallet || null;
    metrics = met || null;
    if (menu && menu.bot_username) bot = String(menu.bot_username).replace(/^@/, '');
  } catch (_) { /* ignore */ }
  if (state.nav !== 'me') return;
  state.me.loaded = true;
  state.me.walletResp = walletResp;
  state.me.mine = mineGroups;
  state.me.groupsCount = mineGroups.length;
  state.me.metrics = metrics;
  state.me.bot = bot;
  renderMe();
}

function meRow(icon, iconClass, title, meta, onClick) {
  return h('button', { type: 'button', class: 'me-row', onclick: onClick },
    h('span', { class: `me-row-ic ${iconClass}`, text: icon }),
    h('span', { class: 'me-row-title', text: title }),
    meta ? h('span', { class: 'me-row-meta', text: meta }) : null,
    h('span', { class: 'chev', text: '›' }));
}

const PAY_STATUS = { created: '已创建', pending: '待支付', paid: '已支付', expired: '已过期', failed: '失败' };

function meStats() {
  const list = Array.isArray(state.me.mine) ? state.me.mine : [];
  const groups = list.filter((x) => x && x.kind !== 'channel');
  const channels = list.filter((x) => x && x.kind === 'channel');
  return { list, groups, channels };
}
function meWallet() {
  return state.me.walletResp && state.me.walletResp.wallet ? state.me.walletResp.wallet : null;
}
function usdt2(cents) { return (Number(cents || 0) / 100).toFixed(2); }
function usdt4(cents) { return (Number(cents || 0) / 100).toFixed(4); }
function goMe(page, extra) {
  if (page) state.me.page = page;
  if (extra) Object.assign(state.me, extra);
  window.scrollTo({ top: 0 });
  renderMe();
}
function meAction(label, onClick, cls) {
  return h('button', { type: 'button', class: 'me-action' + (cls ? ' ' + cls : ''), text: label, onclick: onClick });
}
function meLines(lines) {
  return h('div', { class: 'me-lines', text: lines.join('\n') });
}
function meCard(title, lines) {
  return h('div', { class: 'me-card' },
    title ? h('div', { class: 'me-card-title', text: title }) : null,
    meLines(lines));
}
function meActions(nodes) {
  return h('div', { class: 'me-actions' }, nodes);
}
function copyText(text) {
  try {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(() => notify('邀请链接已复制')).catch(() => notify(text));
      return;
    }
  } catch (_) {}
  notify(text);
}

function renderMe() {
  const view = document.getElementById('view');
  const page = state.me.page || 'main';
  let nodes;
  if (page === 'marketing') nodes = renderMeMarketing();
  else if (page === 'bills') nodes = renderMeBills();
  else if (page === 'recharge') nodes = renderMeRecharge();
  else if (page === 'recharge_usdt') nodes = renderMeRechargeUsdt();
  else if (page === 'invite') nodes = renderMeInvite();
  else if (page === 'growth') nodes = renderMeGrowth();
  else if (page === 'report') nodes = renderMeReport();
  else if (page === 'recall') nodes = renderMeRecall();
  else nodes = renderMeMain();
  view.replaceChildren(...nodes);
}

function renderMeMain() {
  const user = tgUser();
  const uid = user && user.id != null ? String(user.id) : '未登录';
  const name = user ? ([user.first_name, user.last_name].filter(Boolean).join(' ') || user.username || 'Telegram 用户') : '猫探用户';
  const wallet = meWallet();
  const st = meStats();
  const ad = wallet ? wallet.ad_balance_cents : 0;
  const earn = wallet ? wallet.earning_balance_cents : 0;
  const first = st.list[0];
  const firstTitle = first && first.title ? String(first.title) : '';
  const auto = st.groups.length;
  const assist = st.channels.length;
  const lines = [
    '👤 我的',
    '🆔 ' + uid + ' · ' + name,
    '',
    '💰 余额',
    '营销 ' + usdt4(ad) + ' · 联盟 ' + usdt4(earn) + ' · 邀请 0.0000',
    '💸 提现：小程序提交，管理员审核。',
    '',
    '👨‍👩‍👧 我的群 ' + st.groups.length + ' · 频道 ' + st.channels.length,
    '📌 待办：自动自荐 ' + auto + ' · 助力 ' + assist,
    '🎯 建议先做：' + (firstTitle ? '为「' + firstTitle + '」开启自荐' : '添加群组或频道后生成增长建议'),
  ];
  const nodes = [meCard('', lines)];
  nodes.push(meActions([
    meAction('📈 营销中心', () => goMe('marketing')),
    meAction('💳 充值', () => goMe('recharge', { rechargeBack: 'main' })),
    meAction('📨 邀请好友', () => goMe('invite'), 'wide'),
    meAction('🚀 猫探增长台' + (auto ? ' · 自动自荐 ' + auto : ''), () => goMe('growth'), 'wide teal'),
    meAction('👥 群组管理', () => { state.groups.tab = 'group'; switchNav('groups'); }),
    meAction('📣 频道管理', () => { state.groups.tab = 'channel'; switchNav('groups'); }),
    meAction('🏠 返回首页', () => switchNav('search'), 'wide'),
  ]));
  return nodes;
}

function renderMeMarketing() {
  const wallet = meWallet();
  const ad = wallet ? wallet.ad_balance_cents : 0;
  const m = state.me.metrics || {};
  const lines = [
    '📈 猫探 营销中心',
    '',
    '🪙 营销余额: ' + usdt2(ad) + ' USDT',
    '',
    '📊 平台搜索活跃',
    '• 收录群频道：' + fmtCount(m.total_peers || 0),
    '• 收录内容：' + fmtCount(m.total_documents || 0),
    '• 今日搜索：' + fmtCount(m.queries_today || 0),
    '• 投放中广告：' + fmtCount(m.active_ad_campaigns || 0),
    '',
    '👇 请选择广告类型',
  ];
  const nodes = [meCard('', lines)];
  const ads = [
    ['🥇', '关键词排名广告'],
    ['🔵', '品牌认证广告'],
    ['🔍', '搜索结果顶部轮播广告'],
    ['⚪', '搜索结果底部按钮'],
    ['📌', '群组置顶轮播广告'],
    ['📣', '频道广告'],
  ];
  nodes.push(meActions(ads.map((a) => meAction(a[0] + ' ' + a[1], () => notify(a[1] + '：请在管理后台创建广告计划。'), 'wide'))));
  nodes.push(meActions([
    meAction('💳 充值', () => goMe('recharge', { rechargeBack: 'marketing' })),
    meAction('📜 历史账单', () => goMe('bills')),
    meAction('🎫 营销优惠码', () => notify('营销优惠码即将上线'), 'wide'),
    meAction('↩️ 返回', () => goMe('main'), 'wide'),
  ]));
  return nodes;
}

function renderMeBills() {
  const orders = state.me.walletResp && Array.isArray(state.me.walletResp.orders) ? state.me.walletResp.orders : [];
  const lines = ['📜 历史账单'];
  if (!orders.length) {
    lines.push('', '暂无充值订单。');
  } else {
    lines.push('');
    for (const o of orders.slice(0, 10)) {
      lines.push('🧾 ' + o.order_id + ' · ' + money(o.amount_cents) + ' · ' + (PAY_STATUS[o.status] || o.status || ''));
    }
  }
  return [meCard('', lines), meActions([meAction('↩️ 返回', () => goMe('marketing'), 'wide')])];
}

function renderMeRecharge() {
  const nodes = [meCard('', ['👇 请选择存款方式'])];
  nodes.push(meActions([
    meAction('⚪ USDT (TRC20)', () => goMe('recharge_usdt'), 'wide'),
    meAction('💰 Okpay 付款', () => notify('Okpay 付款即将上线，请选择 USDT (TRC20)。'), 'wide'),
    meAction('↩️ 返回', () => goMe(state.me.rechargeBack || 'main'), 'wide'),
  ]));
  return nodes;
}

function renderMeRechargeUsdt() {
  const r = state.me.walletResp;
  const provider = r && r.provider;
  const nodes = [meCard('', ['💳 USDT (TRC20) 充值'])];
  if (!provider) {
    nodes.push(meCard('', ['当前实例未启用在线支付，请联系管理员充值。']));
  } else {
    const body = h('div', { class: 'me-card' },
      h('div', { class: 'me-card-title', text: '选择充值金额' }),
      h('p', { class: 'wallet-note', text: String(provider.token || 'USDT').toUpperCase() + ' / ' + String(provider.network || 'TRC20') + ' · 支付成功后自动到账' }));
    const quick = h('div', { class: 'wallet-quick' });
    for (const cents of [1000, 5000, 10000]) {
      quick.append(h('button', { type: 'button', class: 'wallet-btn', text: money(cents), onclick: () => createWalletOrder(cents) }));
    }
    const min = Number(provider.min_cents) || 0;
    const max = Number(provider.max_cents) || 0;
    const input = h('input', {
      class: 'wallet-input', type: 'number', step: '0.01',
      min: String(min / 100), max: String(max / 100),
      placeholder: '自定义金额（' + money(min) + ' – ' + money(max) + '）',
    });
    const custom = h('button', {
      type: 'button', class: 'wallet-btn primary', text: '立即充值',
      onclick: () => {
        const value = parseFloat(input.value);
        if (!Number.isFinite(value) || value <= 0) return notify('请输入正确的充值金额');
        createWalletOrder(Math.round(value * 100));
      },
    });
    body.append(quick, h('div', { class: 'wallet-custom' }, input, custom));
    nodes.push(body);
  }
  nodes.push(meActions([meAction('↩️ 返回', () => goMe('recharge'), 'wide')]));
  return nodes;
}

function renderMeInvite() {
  const user = tgUser();
  const uid = user && user.id != null ? String(user.id) : '';
  const bot = state.me.bot || 'sousou';
  const link = 'https://t.me/' + bot + '?start=a_' + uid;
  const wallet = meWallet();
  const earning = wallet ? wallet.earning_balance_cents : 0;
  const lines = [
    '💌 邀请好友',
    '',
    '🎁 分享奖励：每邀请 1 个有效用户，奖励 0.2024 USDT',
    '🎁 二级分享奖励：好友再邀请 1 个有效用户，奖励 0.002 USDT',
    '🎁 搜索奖励：好友每次使用搜索，最高奖励 0.03 USDT',
    '🎁 二级搜索奖励：好友的好友搜索，奖励 0.0009 USDT',
    '',
    '💡 奖励余额满 30 USDT 可在小程序申请提现，管理员人工审核后处理',
    '🛡️ 正常收益会继续累计；异常流量会在提现审核时复核',
    '⚠️ 虚假用户/刷量会被封禁并取消违规收益',
    '',
    '💰 奖励余额: 0.0000',
    '💰 预计今日搜索收益: 0（次日发放到奖励余额）',
    '👛 群主收益余额: ' + usdt4(earning),
    '',
    '🔗 邀请链接（点击复制）：',
  ];
  const nodes = [meCard('', lines), h('button', { type: 'button', class: 'me-invite-link', text: link, onclick: () => copyText(link) })];
  const shareText = encodeURIComponent('来猫探搜索，发现更多频道与群组');
  nodes.push(meActions([
    meAction('📨 电报分享 ↗', () => openLink('https://t.me/share/url?url=' + encodeURIComponent(link) + '&text=' + shareText)),
    meAction('𝕏 分享到 X ↗', () => openLink('https://twitter.com/intent/tweet?url=' + encodeURIComponent(link) + '&text=' + shareText)),
    meAction('📊 佣金账单', () => notify('暂无佣金记录')),
    meAction('👫 下级列表', () => notify('暂无下级邀请记录')),
    meAction('💸 申请提现', () => notify('奖励余额满 30 USDT 后可申请提现'), 'wide'),
    meAction('🏆 今日邀请排行榜', () => notify('今日邀请排行榜暂无数据'), 'wide'),
    meAction('🎁 红利计划1 ↗', () => notify('红利计划即将上线')),
    meAction('🎁 红利计划2 ↗', () => notify('红利计划即将上线')),
    meAction('↩️ 返回', () => goMe('main'), 'wide'),
  ]));
  return nodes;
}

function renderMeGrowth() {
  const st = meStats();
  const first = st.list[0];
  const firstTitle = first && first.title ? String(first.title) : '';
  const auto = st.groups.length;
  const assistShare = st.groups.filter((g) => g.username).length;
  const recall = st.list.length;
  const lines = [
    '🚀 猫探增长台',
    '把搜索曝光、免费增长、付费放大和商业承接放在一个地方。',
    '',
    '📊 经营总览',
    '管理资产：群组 ' + st.groups.length + ' · 频道 ' + st.channels.length,
    '搜索流量：近7天曝光 0（群频道 0 · 频道内容 0）',
    '增长结果：相似推荐获得 0 次点击 · 互推点击 0',
    '增长动作：自动自荐 0 次 · 互推 0 次 · 助力 0',
    '',
    '🩺 经营诊断',
    '待提交收录：0',
    '待开通内容收录：0',
    '可开启自动自荐：' + auto,
    '可开启 猫探互推：0',
    '可分享助力链接：' + assistShare,
    '待召回对象：' + recall,
  ];
  if (firstTitle) lines.push('例如：' + firstTitle);
  lines.push('');
  if (auto > 0) lines.push('下一步：有 ' + auto + ' 个 chat 可以开启自动自荐，先补基础曝光。');
  else lines.push('下一步：添加群组或频道后，再开启自动自荐补充曝光。');
  if (firstTitle) {
    lines.push('');
    lines.push('🎯 优先推进对象');
    lines.push('1. 自动自荐 · ' + firstTitle);
    lines.push('2. 助力分享 · ' + firstTitle);
    lines.push('');
    lines.push('已定位到「' + firstTitle + '」，点击首个高亮按钮可直接处理。');
  }
  const nodes = [meCard('', lines)];
  nodes.push(meActions([
    meAction('📣 ' + (firstTitle ? '为「' + firstTitle + '」开启自荐' : '开启自动自荐'), () => notify('自动自荐功能待后台接入'), 'wide teal'),
    meAction('📈 增长报表', () => goMe('report')),
    meAction('🔔 召回提醒', () => goMe('recall')),
    meAction('👥 群组管理', () => { state.groups.tab = 'group'; switchNav('groups'); }),
    meAction('📣 频道管理', () => { state.groups.tab = 'channel'; switchNav('groups'); }),
    meAction('📈 付费放大', () => notify('付费放大即将上线')),
    meAction('🧧 Botgram变现 ↗', () => notify('Botgram变现即将上线')),
    meAction('↩️ 返回用户中心', () => goMe('main'), 'wide'),
  ]));
  return nodes;
}

function renderMeReport() {
  const st = meStats();
  const recall = st.list.length;
  const lines = [
    '📈 增长报表',
    '👥 群组资产：' + st.groups.length,
    '📣 频道资产：' + st.channels.length,
    '🟢 已开通内容收录频道：0',
    '🟢 已开启自动自荐：0（群组 0 / 频道 0）',
    '🤝 已开启 猫探互推：0',
    '',
    '📊 累计数据',
    '自荐累计发送：0',
    '自荐累计加分：0.000',
    '互推累计发送：0',
    '互推去重点击：0',
    '相似推荐带出点击：0',
    '相似推荐获得点击：0',
    '助力累计：0',
    '搜索分享带来搜索：0',
    '待召回对象：' + recall,
    '群运营周报：每周一，仅发群主',
    '',
    '📊 近7天趋势',
    '自动自荐：近7天 0 · 持平',
    '互推发送：近7天 0 · 持平',
    '互推点击：近7天 0 · 持平',
    '相似带出：近7天 0 · 持平',
    '相似获得：近7天 0 · 持平',
    '助力：近7天 0 · 持平',
    '搜索分享：近7天 0 · 持平',
    '',
  ];
  if (recall > 0) lines.push('📌 当前优先：有 ' + recall + ' 个 chat 待处理，先补基础曝光。');
  else lines.push('📌 当前优先：暂无待处理项。');
  lines.push('');
  lines.push('🏆 当前带量前三');
  if (st.list.length) {
    st.list.slice(0, 3).forEach((g, i) => {
      lines.push((i + 1) + '. ' + String(g.title || '未命名') + ' · 互推 0 / 相似带出 0 / 相似获得 0 / 助力 0');
    });
  } else {
    lines.push('暂无数据');
  }
  const nodes = [meCard('', lines)];
  nodes.push(meActions([
    meAction(state.me.weeklyReport ? '🔕 关闭群周报' : '🔔 开启群周报', () => {
      state.me.weeklyReport = !state.me.weeklyReport;
      try { localStorage.setItem('sousou_weekly_report', state.me.weeklyReport ? '1' : '0'); } catch (_) {}
      renderMe();
    }, 'wide'),
    meAction('🚀 返回增长台', () => goMe('growth')),
    meAction('🔔 召回提醒', () => goMe('recall')),
    meAction('↩️ 返回用户中心', () => goMe('main'), 'wide'),
  ]));
  return nodes;
}

function renderMeRecall() {
  const st = meStats();
  const lines = ['🔔 召回提醒', '', '待召回对象: ' + st.list.length, '', '优先处理'];
  if (!st.list.length) {
    lines.push('暂无待召回对象。');
  } else {
    st.list.forEach((g, i) => {
      const title = String(g.title || '未命名');
      if (g.kind === 'channel') {
        lines.push((i + 1) + '. 📣 频道可开自荐 · ' + title);
        lines.push('   ↳ 可开启自动自荐，先补基础曝光。');
      } else {
        lines.push((i + 1) + '. 👥 群组收录人数待核验 · ' + title);
        lines.push('   ↳ 在群组管理页核验实时人数，满 50 人可申请收录。');
      }
    });
  }
  const nodes = [meCard('', lines)];
  if (st.list.length) {
    nodes.push(meActions(st.list.slice(0, 6).map((g, i) => meAction((i + 1) + '. ' + String(g.title || '未命名'), () => {
      state.groups.tab = g.kind === 'channel' ? 'channel' : 'group';
      switchNav('groups');
    }, 'wide'))));
  }
  nodes.push(meActions([
    meAction('🚀 返回增长台', () => goMe('growth')),
    meAction('📈 增长报表', () => goMe('report')),
    meAction('↩️ 返回用户中心', () => goMe('main'), 'wide'),
  ]));
  return nodes;
}

async function createWalletOrder(cents) {
  try {
    const r = await api('/api/payments/webapp/create', {
      method: 'POST',
      body: JSON.stringify({ amount_cents: cents }),
    });
    const url = safeUrl(r.payment_url || '');
    if (url) openLink(url);
    notify(`订单 ${r.order_id} 已创建，支付成功后自动到账。`);
    window.setTimeout(() => { if (state.nav === 'me') loadMe(); }, 1500);
  } catch {
    notify('创建支付订单失败，请稍后重试');
  }
}

// ---------------------------------------------------------------------------
// 事件绑定
// ---------------------------------------------------------------------------

document.getElementById('search-btn').addEventListener('click', () => {
  const q = document.getElementById('q-box').value.trim();
  if (q) runSearch(q);
  else goHome();
});

const qBox = document.getElementById('q-box');
qBox.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') {
    e.preventDefault();
    document.getElementById('search-btn').click();
  }
});
qBox.addEventListener('input', () => {
  syncSearchClear();
  // 清空输入即自动回退到首页（不再需要返回按钮）。
  if (!qBox.value.trim() && state.query) goHome();
});
document.getElementById('search-clear').addEventListener('click', () => {
  qBox.value = '';
  syncSearchClear();
  if (state.query) goHome();
  else { renderHome(); qBox.focus(); }
});

for (const tab of document.querySelectorAll('#home-segments .home-tab')) {
  tab.addEventListener('click', () => {
    const seg = tab.dataset.seg;
    if (!seg || !HOME_SEGMENTS.includes(seg) || state.segment === seg) return;
    state.segment = seg;
    state.hotMenuOpen = false;
    state.hotSeq++;
    state.feedSeq++;
    state.reqSeq++;
    window.scrollTo({ top: 0 });
    renderHome();
  });
}

for (const item of document.querySelectorAll('#bottom-nav .nav-item')) {
  item.addEventListener('click', () => switchNav(item.dataset.nav));
}

updateChrome();
renderHome();
