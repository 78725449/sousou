// Mini App（品牌名由 /api/brand 决定）：首页「热搜 / 新秀 / 频道 / 群组 / 内容」+ 搜索（综合/8 类筛选/最新/未成年过滤）+ 发现 / 增长 / 我的。
//
// Everything rendered here is crawled, untrusted text: nodes are built with
// createElement/textContent only, and links pass through safeUrl(). The user's identity
// is never sent as a bare id; every request carries Telegram's signed initData, which
// the server verifies before personalising or recording anything.

const tg = window.Telegram && window.Telegram.WebApp;
const initData = (tg && tg.initData) || '';

// 品牌配置：来自 /api/brand（后台「系统设置 → 品牌配置」），禁止在 MiniApp 写死品牌名。
const BRAND = { name: '搜搜', latin: 'SouSou', official_channel: '', backup_bot: '' };
async function loadBrand() {
  try {
    const res = await api('/api/brand');
    if (res && res.brand) Object.assign(BRAND, res.brand);
  } catch (_) { /* 保留默认品牌，不阻塞渲染 */ }
  document.title = `${BRAND.name} · 搜索与热点`;
}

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

const HOME_TABS = [
  { code: 'hot', label: '🔥热搜' },
  { code: 'new', label: '⭐新秀' },
  { code: 'channel', label: '📣频道' },
  { code: 'group', label: '👥群组' },
  { code: 'video', label: '🎉内容' },
];
const HOME_SEGMENTS = HOME_TABS.map((t) => t.code);

const RANK_DEF_KEY = { new: 'newcomer', channel: 'channel', group: 'group', video: 'video' };

const RANK_TITLES = {
  channel: '📣 频道排行榜',
  group: '👥 群组排行榜',
  video: '🎉 内容总榜',
  new: '⭐ 新秀排行榜',
};

const CONTENT_SUBS = [
  { code: 'video', label: '视频', icon: '🎬', facet: 'video' },
  { code: 'photo', label: '图片', icon: '🖼️', facet: 'photo' },
  { code: 'music', label: '音乐', icon: '🎧', facet: 'audio' },
  { code: 'message', label: '聊天', icon: '💬', facet: 'post' },
  { code: 'file', label: '文件', icon: '📁', facet: 'file' },
];

const SEARCH_CHIPS = [
  { code: 'all', label: '全部' },
  { code: 'channel', label: '📣 频道' },
  { code: 'group', label: '👥 群组' },
  { code: 'content', label: '🎉 内容' },
];

const VIDEO_FILTERS = [
  { code: 'all', label: '不限' },
  { code: 'long', label: '长片 >15分钟' },
  { code: 'hd', label: '高清' },
  { code: 'sub', label: '中字' },
];


const KIND_LABELS = {
  channel: '频道', group: '群组', video: '视频', photo: '图片', audio: '音乐',
  post: '消息', bot: '机器人', file: '文件', article: '文章', sticker: '贴纸',
};

function freshSearch() {
  return { chip: 'all', sort: 'rel', minor: false, videoFilter: 'all', contentKind: '', cursor: null, data: null, record: true, filtersOpen: false, taskId: null, tracked: {} };
}

function loadFlag(key) {
  try { return localStorage.getItem(key) === '1'; } catch (_) { return false; }
}
function saveFlag(key, val) {
  try { localStorage.setItem(key, val ? '1' : '0'); } catch (_) { /* private mode */ }
}
const FAVORITES_KEY = 'sousou_favorites';
function loadFavorites() {
  try {
    const arr = JSON.parse(localStorage.getItem(FAVORITES_KEY) || '[]');
    return Array.isArray(arr) ? arr.filter((x) => x && x.doc_id) : [];
  } catch (_) { return []; }
}
function saveFavorites(list) {
  try { localStorage.setItem(FAVORITES_KEY, JSON.stringify(list.slice(0, 200))); } catch (_) { /* ignore */ }
}
function addFavoriteDoc(d) {
  const list = loadFavorites();
  if (list.some((x) => x.doc_id === d.doc_id)) return;
  list.unshift({
    doc_id: d.doc_id || '',
    title: d.title || d.peer_title || '',
    url: d.url || '',
    doc_kind: d.doc_kind || '',
    peer_title: d.peer_title || '',
    saved_at: Date.now(),
  });
  saveFavorites(list);
}
function removeFavoriteDoc(docId) {
  saveFavorites(loadFavorites().filter((x) => x.doc_id !== docId));
  try { localStorage.removeItem(`sousou_fav_${docId}`); } catch (_) { /* ignore */ }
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
  segment: 'hot',       // hot | channel | group | video（内容）| new
  contentSub: '',       // '' = 内容总榜；video/photo/music/message/file = 内容子榜
  hotWindow: 'today',   // today | yesterday | 3d | 7d | month (default: 今天)
  hotAll: false,        // 成人热点 click switches to the 全部热点 menu
  hotMenuOpen: false,   // hot time-window dropdown
  query: '',            // active search query; empty = home view
  hot: { window: null, data: null },
  search: freshSearch(),
  hotSeq: 0,
  rankSeq: 0,
  rankings: null,
  reqSeq: 0,
  discover: null,
  groups: { tab: 'all', issue: 'all', growthTab: 'overview', selectedChatId: null, configOpen: false, configActive: 'security', configSel: {}, configExtraOpen: {}, data: null },
  me: {
    loaded: false,
    walletResp: null,
    groupsCount: 0,
    bot: '',
    showBalance: true,
    assetOpen: false,
    page: '',             // '' | invite | tasks | favorites | bots
    tasks: [],
    botsData: null,
    bots: [],
    botsLoading: false,
    inviteLink: '',
    inviteLoading: false,
    digest: loadFlag('sousou_daily_digest'),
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

async function openTrackedToken(token, fallbackUrl) {
  if (token && initData) {
    try {
      const res = await api('/api/traffic/open', { method: 'POST', body: JSON.stringify({ token }) });
      if (res && res.url) { openLink(res.url); return; }
    } catch (_) { /* fall through to server target */ }
  }
  if (fallbackUrl) openLink(fallbackUrl);
}

// MiniApp 普通结果直开前上报：同源 fetch keepalive，失败静默；不等待、不中转、不改直开原帖。
function reportMiniAppResultOpen(docId) {
  if (!initData || !docId) return;
  const taskId = Number(state.search && state.search.taskId);
  if (!Number.isFinite(taskId) || taskId <= 0) return;
  try {
    const req = fetch('/api/search/result-open', {
      method: 'POST',
      keepalive: true,
      headers: { 'Content-Type': 'application/json', 'X-Telegram-Init-Data': initData },
      body: JSON.stringify({ doc_id: String(docId), task_id: taskId }),
    });
    if (req && typeof req.catch === 'function') req.catch(() => {});
  } catch (_) { /* 上报失败不阻塞打开原帖 */ }
}

// 结果链接直连采集到的 t.me 链接（Telegram 原生跳到帖子/频道/群组），不做中转。
function openResultLink(raw, docId) {
  reportMiniAppResultOpen(docId);
  if (raw) openLink(raw);
}

async function api(path, options = {}) {
  const res = await fetch(path, {
    ...options,
    headers: { 'Content-Type': 'application/json', 'X-Telegram-Init-Data': initData, ...(options.headers || {}) },
  });
  if (!res.ok) {
    let msg = `HTTP ${res.status}`;
    try {
      const data = await res.clone().json();
      if (data && typeof data.error === 'string' && data.error) msg = data.error;
    } catch (_) { /* non-JSON error */ }
    throw new Error(msg);
  }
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
      await api('/api/search/like', {
        method: 'POST',
        body: JSON.stringify({
          doc_id: d.doc_id,
          doc_kind: d.doc_kind,
          task_id: state.search.taskId || null,
        }),
      });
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
  const key = p.order_id ? `ad_order:${Number(p.order_id)}`
    : (p.campaign_id ? `ad_campaign:${Number(p.campaign_id)}` : '');
  const token = key && state.search.tracked ? state.search.tracked[key] : '';
  const target = safeUrl(p.target_url);
  return h('article', { class: 'post' },
    h('div', { class: 'post-head' },
      h('div', { class: 'author' }, h('span', { text: `📢 ${p.advertiser || '推广'}` })),
      h('span', { class: 'promoted-tag', text: '推广 Promoted' })),
    h('div', { class: 'post-title', text: p.title || '' }),
    (token || target) ? h('div', { class: 'actions' },
      h('button', {
        type: 'button', class: 'act-btn open-tg', text: '👉 立即查看详情 ↗',
        onclick: () => { if (token && initData) openTrackedToken(token, target); else if (target) openLink(target); },
      })) : null);
}

function videoHitCard(hit) {
  const d = hit.document || {};
  const m = d.media_meta || {};
  const dur = fmtDur(m.duration_secs);
  const meta = fmtRelative(d.published_at) || (d.peer_title || '');
  const favKey = `sousou_fav_${d.doc_id || ''}`;
  let fav = loadFlag(favKey) || loadFavorites().some((x) => x.doc_id === d.doc_id);
  const favBtn = h('button', { type: 'button', class: `v-act${fav ? ' on' : ''}`, text: fav ? '★ 已收藏' : '☆ 收藏' });
  favBtn.addEventListener('click', () => {
    if (fav) removeFavoriteDoc(d.doc_id || '');
    else addFavoriteDoc(d);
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
    h('button', { type: 'button', class: 'v-title', onclick: () => openResultLink(d.url, d.doc_id) },
      h('span', { text: d.title || d.peer_title || '未命名视频' }),
      h('span', { class: 'v-open', text: '↗' })),
    h('div', { class: 'v-foot' },
      h('span', { class: 'v-meta', text: meta }),
      h('div', { class: 'v-acts' }, shareBtn, favBtn)));
}

// 来源名：显示频道名/群组名；有公开用户名时点击直连 t.me/<username>（原生打开频道/群组）。
function sourceNameNode(d) {
  const name = d.peer_title || (d.peer_username ? '@' + d.peer_username : '未知来源');
  const uname = d.peer_username ? String(d.peer_username).replace(/^@/, '').trim() : '';
  if (!uname) return h('span', { text: name });
  const href = 'https://t.me/' + uname;
  return h('a', { href, title: '打开来源频道/群组', onclick: (e) => { e.preventDefault(); openLink(href); }, text: name });
}

function hitPost(hit) {
  const d = hit.document || {};
  if (d.doc_kind === 'video') return videoHitCard(hit);
  const open = h('button', { type: 'button', class: 'open-tg act-btn', text: '原帖 ↗', onclick: () => openResultLink(d.url, d.doc_id) });
  const kindLabel = KIND_LABELS[d.doc_kind] || d.doc_kind || '';

  return h('article', { class: 'post' },
    h('div', { class: 'post-head' },
      h('div', { class: 'author' },
        sourceNameNode(d),
        kindLabel ? h('span', { class: 'kind-pill', text: kindLabel }) : null,
        Number(hit.peer_tgcred) > 0
          ? h('span', { class: 'verified', title: 'TGCred 权威度', text: `✔ ${Number(hit.peer_tgcred).toFixed(2)}` })
          : null,
        d.peer_username ? h('span', { class: 'handle', text: `@${d.peer_username}` }) : null),
      open),
    h('a', { class: 'post-title', href: d.url || '#', title: '点击跳转到来源', onclick: (e) => { e.preventDefault(); openResultLink(d.url, d.doc_id); }, text: d.title || '' }),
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
  if (HOME_SEGMENTS.includes(state.segment)) {
    if (state.rankings) renderRanking(state.segment);
    else loadRanking(state.segment);
    return;
  }
}

function switchNav(next) {
  if (!next) return;
  state.nav = next;
  state.query = '';
  state.search = freshSearch();
  state.hotSeq++;
  state.rankSeq++;
  state.rankings = null;
  state.reqSeq++;
  state.hotMenuOpen = false;
  state.contentSub = '';
  state.me.page = '';
  if (next === 'search') state.segment = 'hot';
  const input = document.getElementById('q-box');
  if (input) input.value = '';
  window.scrollTo({ top: 0 });
  if (next === 'search') renderHome();
  else if (next === 'discover') { updateChrome(); loadDiscover(); }
  else if (next === 'groups') { updateChrome(); loadGroups(); }
  else { updateChrome(); loadMe(); }
}

function openSegment(seg) {
  state.nav = 'search';
  state.query = '';
  state.segment = seg;
  state.contentSub = '';
  state.search = freshSearch();
  state.hotSeq++;
  state.rankSeq++;
  state.rankings = null;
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

function rankWindowCutoff(code) {
  if (code === 'today') {
    const d = new Date();
    d.setHours(0, 0, 0, 0);
    return d.getTime();
  }
  const days = { '3d': 3, '7d': 7, month: 30, '3m': 90 }[code] || 3;
  return Date.now() - days * 86400000;
}

function rankingItemTime(seg, it) {
  const raw = seg === 'new'
    ? (it && (it.first_indexed_at || it.activity_at))
    : seg === 'video'
      ? (it && (it.published_at || it.activity_at))
      : (it && (it.activity_at || it.last_message_at));
  const t = raw ? Date.parse(raw) : NaN;
  return Number.isFinite(t) ? t : null;
}

function rankingSub(seg, it) {
  const parts = [];
  if (seg === 'video') {
    const src = it.source_peer_title || (it.source_peer_username ? `@${it.source_peer_username}` : '');
    if (src) parts.push(`来源 ${src}`);
    const views = Number(it.views != null ? it.views : it.avg_views) || 0;
    if (views > 0) parts.push(`${fmtCount(views)} 次观看`);
    return parts.join(' · ');
  }
  if (it.username) parts.push(`@${it.username}`);
  if (Number(it.member_count) > 0) parts.push(`${fmtCount(it.member_count)} 人`);
  if (it.grade && it.grade !== '-') parts.push(`评级 ${it.grade}`);
  return parts.join(' · ');
}

async function loadRanking(seg) {
  const view = document.getElementById('view');
  const seq = ++state.rankSeq;
  const title = RANK_TITLES[seg] || '📣 排行榜';
  view.replaceChildren(h('section', { class: 'card rank-card' },
    h('div', { class: 'card-head hot-head' },
      h('div', { class: 'hot-head-title' },
        h('div', { class: 'card-title', text: title }))),
    loadingNode('加载榜单中…')));
  try {
    const data = await api('/api/rankings');
    if (seq !== state.rankSeq) return;
    state.rankings = data;
  } catch {
    if (seq !== state.rankSeq) return;
    view.replaceChildren(errorNode('榜单加载失败，请稍后重试'));
    return;
  }
  if (state.nav !== 'search' || state.query || state.segment !== seg) return;
  renderRanking(seg);
}

function renderRanking(seg) {
  if (!state.rankings) { loadRanking(seg); return; }
  const view = document.getElementById('view');
  const isContent = seg === 'video';
  const activeSub = isContent && state.contentSub
    ? CONTENT_SUBS.find((s) => s.code === state.contentSub)
    : null;
  const title = isContent
    ? (activeSub ? `${activeSub.icon} ${activeSub.label}榜` : '🎉 内容总榜')
    : (RANK_TITLES[seg] || '📣 排行榜');
  const filter = windowFilterNode(() => renderRanking(seg), (code) => { state.hotWindow = code; renderRanking(seg); });
  let all = [];
  if (isContent) {
    const boards = state.rankings.content_boards || {};
    const boardKey = state.contentSub || 'all';
    all = Array.isArray(boards[boardKey]) ? boards[boardKey] : [];
  } else {
    const defKey = RANK_DEF_KEY[seg] || seg;
    const rankings = Array.isArray(state.rankings.rankings) ? state.rankings.rankings : [];
    const def = rankings.find((r) => r && r.def && r.def.key === defKey);
    all = (def && def.snapshot && Array.isArray(def.snapshot.items)) ? def.snapshot.items : [];
  }
  const cutoff = rankWindowCutoff(state.hotWindow);
  const items = all.filter((it) => {
    const t = rankingItemTime(seg, it);
    return t == null || t >= cutoff;
  });
  const list = h('div', { class: 'hot-list rank-list' });
  if (!items.length) {
    list.append(h('div', { class: 'rank-empty' },
      h('div', { class: 'empty', text: '暂无达标榜单数据' })));
  } else {
    items.forEach((it, idx) => {
      const rank = idx + 1;
      const name = String(it.title || it.username || it.target || '未命名');
      const sub = rankingSub(seg, it);
      const keyword = String(it.title || it.username || it.target || '').trim();
      list.append(h('button', {
        type: 'button', class: 'rank-item',
        onclick: () => { if (keyword) runSearch(keyword); },
      },
        h('span', { class: `rank-badge${rank <= 3 ? ' top' : ''}`, text: String(rank) }),
        h('span', { class: 'rank-meta' },
          h('div', { class: 'rank-title', text: name }),
          sub ? h('div', { class: 'rank-sub', text: sub }) : null),
        h('span', { class: 'chev', text: '›' })));
    });
  }
  const subBar = isContent
    ? h('div', { class: 'video-filter-row content-sub-row', role: 'group', 'aria-label': '内容子榜' },
      ...CONTENT_SUBS.map((s) => {
        const on = state.contentSub === s.code;
        return h('button', {
          type: 'button',
          class: `filter-opt${on ? ' active' : ''}`,
          'aria-pressed': String(on),
          title: on ? '再次点击返回内容总榜' : `切换到${s.label}榜`,
          text: `${s.icon} ${s.label}`,
          onclick: () => {
            state.contentSub = on ? '' : s.code;
            renderRanking(seg);
          },
        });
      }))
    : null;
  const card = h('section', { class: 'card rank-card' },
    h('div', { class: 'card-head hot-head' },
      h('div', { class: 'hot-head-title' },
        h('div', { class: 'card-title', text: title })),
      h('div', { class: 'hot-head-right' }, filter)),
    list);
  view.replaceChildren(...(subBar ? [subBar, card] : [card]));
}
// ---------------------------------------------------------------------------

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
  state.rankSeq++;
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
    page_size: 12,
    minor_filter: !!s.minor,
    record_search: !!s.record,
  };
  if (s.taskId) payload.task_id = s.taskId;
  if (s.cursor) payload.cursor = s.cursor;
  if (s.chip === 'channel') payload.branch = 'channel';
  else if (s.chip === 'group') payload.branch = 'group';
  else if (s.chip === 'content') {
    payload.branch = 'content';
    const sub = CONTENT_SUBS.find((x) => x.code === s.contentKind);
    if (sub) payload.facets = { kind: sub.facet };
  } else if (s.chip && s.chip !== 'all') payload.facets = { kind: s.chip };
  if (s.videoFilter && s.videoFilter !== 'all') payload.video_filter = s.videoFilter;
  return payload;
}

async function fetchSearch() {
  const view = document.getElementById('view');
  const s = state.search;
  const seq = ++state.reqSeq;
  try {
    const data = await api('/api/search/explain', { method: 'POST', body: JSON.stringify(buildSearchPayload()) });
    if (seq !== state.reqSeq) return;
    s.data = data;
    s.record = false;
    s.tracked = data.tracked || {};
    if (data.task_id) s.taskId = data.task_id;
    renderSearchResults(data);
  } catch {
    if (seq !== state.reqSeq) return;
    // 游标过期或快照被淘汰：无感回到第一页重新发起一次新搜索。
    if (s.cursor) {
      s.cursor = null;
      s.data = null;
      fetchSearch();
      return;
    }
    view.replaceChildren(errorNode('搜索失败，请稍后重试'));
  }
}

function rerunSearch(mutator) {
  const s = state.search;
  mutator(s);
  s.cursor = null;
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
        rerunSearch((x) => { x.chip = c.code; x.videoFilter = 'all'; x.contentKind = ''; });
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

  // 内容分类：选中「内容」后第二行显示内容子分类（视频/图片/音乐/聊天/文件）
  if (s.chip === 'content') {
    const subRow = h('div', { class: 'video-filter-row content-sub-row', role: 'group', 'aria-label': '内容子分类' });
    for (const sub of CONTENT_SUBS) {
      const on = (s.contentKind || '') === sub.code;
      subRow.append(h('button', {
        type: 'button',
        class: `filter-opt${on ? ' active' : ''}`,
        'aria-pressed': String(on),
        title: on ? '再次点击查看内容总结果' : `只看${sub.label}`,
        text: `${sub.icon} ${sub.label}`,
        onclick: () => {
          rerunSearch((x) => {
            x.contentKind = on ? '' : sub.code;
            x.videoFilter = 'all';
          });
        },
      }));
    }
    nodes.push(subRow);
  }

  // 视频规格：仅在 内容 -> 视频 子分类下显示
  if (s.chip === 'content' && s.contentKind === 'video') {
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

  const rankedAds = Array.isArray(data.ranked_ads) ? data.ranked_ads : [];
  for (const ad of rankedAds) nodes.push(promotedPost(ad));
  if (data.top_ad) nodes.push(promotedPost(data.top_ad));

  const hits = data.hits || [];
  if (!hits.length) {
    nodes.push(h('div', { class: 'empty results-empty', text: '没有找到相关结果，换个关键词或分类试试' }));
  } else {
    nodes.push(...hits.map(hitPost));
  }

  const page = Number(data.page_number) || 1;
  const totalPages = Math.max(1, Number(data.total_pages) || 1);
  const hasPrev = !!data.previous_cursor;
  const hasNext = !!data.next_cursor;
  if (page > 1 || hasPrev || hasNext) {
    nodes.push(h('div', { class: 'pager' },
      h('button', {
        type: 'button',
        class: 'pager-btn',
        disabled: !hasPrev,
        text: '‹ 上一页',
        onclick: () => {
          if (!data.previous_cursor) return;
          s.cursor = data.previous_cursor;
          s.data = null;
          s.record = false;
          state.reqSeq++;
          document.getElementById('view').replaceChildren(loadingNode('搜索中…'));
          fetchSearch().then(() => window.scrollTo({ top: 0 }));
        },
      }),
      h('span', { class: 'pager-info', text: `第 ${page} / ${totalPages} 页` }),
      h('button', {
        type: 'button',
        class: 'pager-btn',
        disabled: !hasNext,
        text: '下一页 ›',
        onclick: () => {
          if (!data.next_cursor) return;
          s.cursor = data.next_cursor;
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
// 发现页：信息地图 + 分类命中关键词浏览器
// ---------------------------------------------------------------------------

async function loadDiscover() {
  const view = document.getElementById('view');
  view.replaceChildren(loadingNode('加载发现…'));
  let rankings = [];
  let dims = {};
  let menu = {};
  let discoverData = { categories: [], new_hot: [] };
  try {
    const [r1, r2, r3, r4] = await Promise.all([
      api('/api/rankings').catch(() => ({ rankings: [] })),
      api('/api/dimensions').catch(() => ({ categories: [], facets: [], quick_filters: [] })),
      api('/api/menu').catch(() => ({ menu_items: [], bot_username: null })),
      api('/api/discover/categories?window=3d&limit=8').catch(() => ({ categories: [], new_hot: [] })),
    ]);
    rankings = (r1 && r1.rankings) || [];
    dims = r2 || {};
    menu = r3 || {};
    discoverData = r4 || discoverData;
  } catch (_) {
    rankings = [];
    dims = {};
    menu = {};
  }
  if (state.nav !== 'discover') return;
  const prevSelected = state.discover && Number.isFinite(Number(state.discover.selected))
    ? Number(state.discover.selected)
    : 0;
  state.discover = {
    rankings, dims, menu,
    categories: (discoverData && discoverData.categories) || [],
    newHot: (discoverData && discoverData.new_hot) || [],
    selected: prevSelected,
  };
  renderDiscover();
}

const _discoveryTracked = new Set();
function trackDiscovery(event, kind, ref, meta) {
  if (!initData || !ref) return;
  const key = `${event}:${kind}:${ref}`;
  if (event !== 'click' && _discoveryTracked.has(key)) return;
  _discoveryTracked.add(key);
  api('/api/webapp/discovery/events', {
    method: 'POST',
    body: JSON.stringify({ event, target_kind: kind, target_ref: ref, meta: meta || null }),
  }).catch(() => {});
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

  // 2) 分类命中关键词浏览器：左侧分类导航 + 右侧实际命中该分类的关键词（按搜索次数排序）
  // 分类完全由后台维护（热搜管理 → 内容分类）：新增/删除/排序同时作用于 Bot 与 Miniapp；
  // 关键词只来自实际搜索命中，不再拼接分类词表兜底。
  const apiCategories = Array.isArray(d.categories) ? d.categories.filter((x) => x && x.name) : [];
  const categoryList = apiCategories.length
    ? apiCategories.map((x) => ({
      icon: x.emoji || '•',
      name: String(x.name),
      keywords: (Array.isArray(x.keywords) ? x.keywords : [])
        .map((k) => (typeof k === 'string' ? k : (k && k.keyword) || ''))
        .filter(Boolean),
    }))
    : [];
  if (!categoryList.length) {
    nodes.push(h('section', { class: 'disc-browser' },
      h('div', { class: 'empty', text: '暂无分类，请在后台「热搜管理 → 内容分类」创建。' })));
    view.replaceChildren(...nodes);
    return;
  }
  const catCount = categoryList.length;
  const selIdx = Math.min(Math.max(Number(d.selected) || 0, 0), Math.max(catCount - 1, 0));
  const selCat = categoryList[selIdx] || { icon: '•', name: '分类', keywords: [] };
  const nav = h('div', { class: 'disc-nav', id: 'disc-nav', role: 'tablist', 'aria-label': '内容分类' });
  categoryList.forEach((cat, i) => {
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
  trackDiscovery('served', 'category', selCat.name, { keywords: (selCat.keywords || []).slice(0, 8) });
  (selCat.keywords || []).forEach((kw, i) => {
    kwList.append(h('button', {
      type: 'button',
      class: 'disc-kw-row',
      onclick: () => { trackDiscovery('click', 'keyword', kw, { category: selCat.name }); runSearch(kw); },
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
  const cats = (data.dims && Array.isArray(data.dims.categories))
    ? data.dims.categories.filter((c) => c && c.enabled !== false)
    : [];
  const nodes = [];

  // 发现分类（群频道榜只在首页榜单展示，增长页不再重复展示）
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
// 增长页：经营概览/增长事项 + 群频道管理 + 添加新的群频道 + 发现页迁入组件
// ---------------------------------------------------------------------------

async function loadGroups() {
  const view = document.getElementById('view');
  view.replaceChildren(loadingNode('加载增长…'));
  let bot = '';
  let groups = [];
  let authenticated = false;
  let summary = null;
  let dims = {};
  try {
    const [dimsResp, growth] = await Promise.all([
      api('/api/dimensions').catch(() => ({ categories: [], facets: [], quick_filters: [] })),
      api('/api/webapp/growth').catch(() => ({ authenticated: false, groups: [], bot_username: null })),
    ]);
    dims = dimsResp || {};
    if (growth && growth.bot_username) bot = String(growth.bot_username).replace(/^@/, '');
    if (growth && Array.isArray(growth.groups)) groups = growth.groups;
    summary = growth && growth.summary ? growth.summary : null;
    authenticated = !!(growth && growth.authenticated);
  } catch (_) { /* keep empty */ }
  if (state.nav !== 'groups') return;
  state.groups.data = { bot, groups, authenticated, summary, dims };
  state.me.groupsCount = (summary ? Number(summary.groups || 0) + Number(summary.channels || 0) : groups.length);
  renderGroups();
}
const GROUP_EXTRA_CONFIGS = [
  { key: 'quick_button', title: '输入快捷按钮' },
  { key: 'keyword_reply', title: '关键词回复' },
  { key: 'timed_message', title: '定时消息' },
  { key: 'search_earnings', title: '搜索与收益' },
  { key: 'index_promotion', title: '收录与推广' },
];

function groupExtraConfigOn(item, key) {
  const m = item.securityModules || {};
  if (key === 'quick_button') return !!(item.menuConfigured || m.quick_menu);
  if (key === 'keyword_reply') return !!m.keyword_reply;
  if (key === 'timed_message') return !!(item.timedAdsConfigured || m.timed_message);
  if (key === 'search_earnings') return !!(m.search_earnings || (item.triggerMode && item.triggerMode !== 'off'));
  if (key === 'index_promotion') return !!(m.index_promotion || item.allowPublicIndex);
  return false;
}

const CHANNEL_CONFIG_DETAILS = {
  exposure: { title: '曝光与转化', items: ['今日曝光', '昨日曝光', '近7天曝光', '近30天曝光', '频道内容曝光'] },
  content: { title: '内容运营', items: ['内容收录', '定时发帖', '自动按钮', '置顶内容'] },
  growth: { title: '增长推广', items: ['自动自荐', BRAND.name + '互推', '助力链接', '搜索分享'] },
  monetize: { title: '广告变现', items: ['频道广告', '置顶轮播', '收益账单'] },
  base: { title: '基础与权限', items: ['管理员状态', '频道资料', '进入频道'] },
};

const GROUP_CONFIG_DETAILS = {
  security: { title: '安全治理', items: ['白名单', '违禁词(12)', '消息过滤', '风控日志', '高级安全', '操作审计'] },
  join: { title: '入群管理', items: ['申请验证', '身份验证', '强关频道', '新成员观察', '欢迎消息', '设置欢迎语'] },
  welcome: { title: '欢迎消息', items: ['设置欢迎文字', '设置欢迎按钮'] },
};

const GROUP_SECURITY_STRATEGIES = [
  {
    code: 'robust', icon: '🛡', title: '稳健守群',
    desc: '兼顾正常聊天与基础防护，适合大多数群',
    changes: [
      '基础反垃圾：关闭 → 开启',
      '频道马甲清理：关闭 → 开启',
      '入群验证：关闭 → 开启',
      '新成员限制：关闭 → 开启',
      '违禁词：0 项 → 12 项',
    ],
  },
  {
    code: 'strict', icon: '🚨', title: '严格反广告',
    desc: '链接和转发较多、广告攻击频繁的群',
    changes: [
      '基础反垃圾：关闭 → 开启',
      '频道马甲清理：关闭 → 开启',
      '入群验证：关闭 → 开启',
      '新成员限制：关闭 → 开启',
      '违禁词：0 项 → 12 项',
      '链接清理：关闭 → 开启',
      '转发清理：关闭 → 开启',
      '反刷屏：关闭 → 开启',
    ],
  },
  {
    code: 'growth', icon: '🚀', title: '拉新活跃',
    desc: '用欢迎、签到积分和邀请奖励提升留存',
    changes: [
      '开启默认欢迎消息与 1 分钟自动清理',
      '开启签到积分、发言积分与邀请积分',
      '开启积分抽奖入口和服务消息清理',
      '不自动开启群内搜索、自荐或互推',
    ],
  },
];

function groupModuleItems(item) {
  const m = item.securityModules || {};
  const policy = item.securityPolicy || '';
  const securePolicy = policy === 'robust' || policy === 'strict';
  const growthPolicy = policy === 'growth';
  return [
    { key: 'security', icon: '🛡', label: '安全治理', on: !!(m.safe_governance || securePolicy || item.safeMode || item.captchaEnabled || item.shieldWordsCount > 0) },
    { key: 'join', icon: '📙', label: '入群管理', on: !!(m.join_management || securePolicy || item.captchaEnabled || item.autoDeleteSecs > 0) },
    { key: 'welcome', icon: '👋', label: '欢迎消息', on: !!(m.welcome || growthPolicy || item.welcomeConfigured) },
    { key: 'menu', icon: '⌨️', label: '快捷菜单', on: !!(m.quick_menu || item.menuConfigured) },
    { key: 'keyword', icon: '💬', label: '关键词回复', on: !!(m.keyword_reply) },
    { key: 'timed', icon: '⏰', label: '定时消息', on: !!(m.timed_message || item.timedAdsConfigured) },
    { key: 'points', icon: '🎯', label: '积分/签到', on: !!(m.points_checkin || growthPolicy) },
    { key: 'lottery', icon: '🎲', label: '抽奖', on: !!(m.lottery || growthPolicy) },
    { key: 'search', icon: '🔍', label: '搜索与收益', on: !!(m.search_earnings || (item.triggerMode && item.triggerMode !== 'off')) },
    { key: 'index', icon: '📈', label: '收录与推广', on: !!(m.index_promotion || item.allowPublicIndex) },
    { key: 'stats', icon: '📊', label: '群统计', on: !!(m.stats) },
    { key: 'perms', icon: '🔒', label: '设置权限', on: !!(m.permissions) },
    { key: 'profile', icon: '📋', label: '群资料', on: !!(m.profile) },
  ];
}

async function applyGroupPolicy(chatId, strategy) {
  const meta = GROUP_SECURITY_STRATEGIES.find((s) => s.code === strategy);
  try {
    await api('/api/webapp/growth/policy', {
      method: 'POST',
      body: JSON.stringify({ chat_id: chatId, strategy: strategy }),
    });
    notify('已应用策略：' + (meta ? meta.title : strategy));
    await loadGroups();
  } catch (_) {
    notify('安全策略保存失败，请稍后重试');
  }
}

async function toggleGrowthAction(chatId, key, value, label) {
  try {
    await api('/api/webapp/growth/toggle', {
      method: 'POST',
      body: JSON.stringify({ chat_id: chatId, key: key, value: value }),
    });
    notify('已' + (value ? '开启' : '关闭') + (key === 'self_recommend' ? '自动自荐' : '互推'));
    await loadGroups();
  } catch (_) {
    notify((label || '增长开关') + '保存失败，请稍后重试');
  }
}

function growthOverviewLines(item) {
  const lines = [];
  if (!item) return ['请先添加并选择一个群组或频道。'];
  if (item.kind === 'channel') {
    lines.push('👥 成员：' + fmtCount(item.members || 0) + (item.onlineCount ? ' · 在线 ' + fmtCount(item.onlineCount) : ''));
    lines.push('🤖 ' + (item.admin ? '✅ 管理员' : '管理员：待确认'));
    lines.push('🔎 频道收录：' + (item.indexed ? '✅ 已收录' : item.submissionStatus === 'pending' ? '⏳ 审核中' : item.submissionStatus === 'rejected' ? '❌ 已驳回' : '💡 待申请收录'));
    lines.push('🤖 机器人管理员：' + (item.botAdmin ? '✅ 已就绪' : '❌ 请先在频道设置管理员'));
    lines.push('📚 内容收录：' + (item.indexed ? '✅ 可用' : '⚠️ 暂不可用'));
    lines.push('📊 近7天搜索曝光：' + Math.round(Number(item.avgViews) || 0));
    lines.push('📣 自动自荐：' + (item.selfRecommend ? '✅ 已开启' : '⬜️ 未开启'));
    lines.push('🤝 互推：' + (item.mutualPush ? '✅ 已开启' : '⬜️ 未开启'));
  } else {
    lines.push('群组成员数：' + fmtCount(item.members || 0));
    lines.push('群组状态：' + (item.botAdmin ? '机器人在群内且是管理员' : '机器人尚未设为管理员'));
    lines.push('🔎 群组收录：' + (item.indexed ? '✅ 已收录' : item.submissionStatus === 'pending' ? '⏳ 审核中' : item.submissionStatus === 'rejected' ? '❌ 已驳回' : '💡 待申请收录'));
    lines.push('📣 ' + BRAND.name + '自动自荐：' + (item.selfRecommend ? '✅ 每 ' + Number((item.growth || {}).self_interval_days || 1) + ' 天 1 次' : '❌ 未开启'));
    lines.push('🤝 ' + BRAND.name + '互推：' + (item.mutualPush ? '✅ 已开启' : '❌ 未开启'));
    lines.push('☁️ 互推搜索加成：' + (item.allowPublicIndex ? '✅ 已参与搜索加成' : '群组暂不参与搜索加成'));
    lines.push('📈 自荐加分：0.000');
    lines.push('🧾 自荐累计发送：0');
    lines.push('☁️ 互推累计发送：0');
    lines.push('👆 互推去重点击：0');
    lines.push('群组分类：🥲 未分类');
    lines.push('🔍 相似推荐带出点击：0');
    lines.push('🎯 相似推荐获得点击：0');
    lines.push('群组创建时间：' + (item.createdAt || '-'));
    lines.push('群组更新时间：' + (item.updatedAt || '-'));
  }
  return lines;
}

function growthIssuesFor(item) {
  if (!item) return [];
  const issues = [];
  if (!item.indexed) {
    if (item.submissionStatus === 'pending') {
      issues.push({
        title: '收录状态：⏳ 审核中',
        desc: '申请已进入审核队列，审核通过后会按算法权重进入对应榜单。',
      });
    } else {
      issues.push({
        title: item.kind === 'channel' ? '频道收录待申请' : '收录状态：待申请收录',
        desc: item.kind === 'channel'
          ? '提交频道收录申请，审核通过后会进入观察期。'
          : '点击「核验人数并申请」，系统会读取 Telegram 实时人数。达到 50 人可提交审核。',
        action: item.kind === 'channel' ? '申请收录' : '核验人数并申请',
        applyIndex: true,
      });
    }
  }
  if (item.kind === 'channel') {
    if (!item.indexed) issues.push({ title: '内容收录暂不可用', desc: '等待频道收录通过后再开启内容收录。' });
    if (!item.selfRecommend) issues.push({ title: '自动自荐未开启', desc: '开启后按周期自动推荐频道内容，提升搜索曝光。', action: '开启自动自荐', growthKey: 'self_recommend', growthValue: true });
    if (!item.mutualPush) issues.push({ title: '互推未开启', desc: '开启后可参与群频道互推。', action: '开启互推', growthKey: 'mutual_push', growthValue: true });
  } else {
    issues.push({
      title: '⚠️ 收录申请：' + (item.indexed ? '✅ 已收录' : item.submissionStatus === 'pending' ? '⏳ 审核中' : '待核验实时人数（至少 50 人）'),
      desc: '',
      action: !item.indexed && item.submissionStatus !== 'pending' ? '申请收录' : '',
      applyIndex: !item.indexed && item.submissionStatus !== 'pending',
    });
    issues.push({ title: '⚠️ ' + BRAND.name + '自动自荐：' + (item.selfRecommend ? '✅ 已开启' : '成员数需超过 100'), desc: '', action: item.selfRecommend ? '' : '开启自动自荐', growthKey: item.selfRecommend ? '' : 'self_recommend', growthValue: true });
    issues.push({ title: '⚠️ ' + BRAND.name + '互推：' + (item.mutualPush ? '✅ 已开启' : '成员数需超过 100'), desc: '', action: item.mutualPush ? '' : '开启互推', growthKey: item.mutualPush ? '' : 'mutual_push', growthValue: true });
    issues.push({ title: '⚠️ 相似推荐带出点击：累计 0', desc: '' });
    issues.push({ title: '⚠️ 相似推荐获得点击：累计 0', desc: '' });
    if (!(item.securityPolicy === 'robust' || item.securityPolicy === 'strict' || item.securityPolicy === 'growth')) {
      issues.push({
        title: '安全配置',
        desc: '尚未配置群安全策略，选择快捷策略即可一键完成基础防护与增长设置。',
        action: '选择策略',
        focusSecurity: true,
      });
    }
  }
  return issues;
}

function growthReportNodes(all, selected, onSelect) {
  const nodes = [];
  const groups = all.filter((x) => x.kind === 'group');
  const channels = all.filter((x) => x.kind === 'channel');
  const indexed = all.filter((x) => x.indexed);
  const selfOn = all.filter((x) => x.selfRecommend);
  const mutualOn = all.filter((x) => x.mutualPush);
  const canSelf = all.filter((x) => !x.selfRecommend);
  const canMutual = all.filter((x) => !x.mutualPush);
  const shareable = all.filter((x) => !!x.username);
  const recall = all.filter((x) => growthIssuesFor(x).length > 0);

  const report = h('div', { class: 'growth-card' },
    h('div', { class: 'growth-card-title', text: '📊 增长报表' }));
  const lines = [
    '👥 群组资产：' + groups.length,
    '📣 频道资产：' + channels.length,
    '📥 已开通收录：' + indexed.length + '（群 ' + groups.filter((x) => x.indexed).length + ' / 频道 ' + channels.filter((x) => x.indexed).length + '）',
    '🔁 已开启自动自荐：' + selfOn.length,
    '🤝 已开启 ' + BRAND.name + '互推：' + mutualOn.length,
  ];
  const body = h('div', { class: 'growth-lines' });
  for (const line of lines) body.append(h('div', { class: 'growth-line', text: line }));
  report.append(body);
  nodes.push(report);

  const diag = h('div', { class: 'growth-card' },
    h('div', { class: 'growth-card-title', text: '🩺 经营诊断' }));
  const diagBody = h('div', { class: 'growth-lines' });
  const diagLines = [
    '待提交收录：' + all.filter((x) => !x.indexed).length,
    '待开通内容收录：' + channels.filter((x) => x.indexed === false).length,
    '可开启自动自荐：' + canSelf.length,
    '可开启 ' + BRAND.name + '互推：' + canMutual.length,
    '可分享助力链接：' + shareable.length,
    '待召回对象：' + recall.length,
  ];
  for (const line of diagLines) diagBody.append(h('div', { class: 'growth-line', text: line }));
  if (recall.length) {
    diagBody.append(h('div', { class: 'growth-line', text: '➡️ 下一步：有 ' + recall.length + ' 个群频道待处理，先补基础曝光。' }));
    diagBody.append(h('div', { class: 'growth-line', text: '🥇 优先推进对象：' + recall.slice(0, 2).map((x) => x.title).join(' / ') }));
  } else {
    diagBody.append(h('div', { class: 'growth-line', text: '➡️ 下一步：当前没有待处理事项，保持运营节奏即可。' }));
  }
  diag.append(diagBody);
  nodes.push(diag);

  const sumKey = (k) => all.reduce((n, x) => n + Number((x.growth || {})[k] || 0), 0);
  const cum = h('div', { class: 'growth-card' },
    h('div', { class: 'growth-card-title', text: '📊 累计数据' }));
  const cumBody = h('div', { class: 'growth-lines' });
  for (const line of [
    '自荐累计发送：' + sumKey('self_sent'),
    '自荐累计加分：' + sumKey('self_score').toFixed(3),
    '互推累计发送：' + sumKey('mutual_sent'),
    '互推去重点击：' + sumKey('mutual_click'),
    '相似推荐带出点击：' + sumKey('similar_out'),
    '相似推荐获得点击：' + sumKey('similar_in'),
    '助力累计：' + sumKey('assist'),
    '搜索分享带来搜索：' + sumKey('share_search'),
  ]) cumBody.append(h('div', { class: 'growth-line', text: line }));
  cum.append(cumBody);
  nodes.push(cum);

  const trend = h('div', { class: 'growth-card' },
    h('div', { class: 'growth-card-title', text: '📈 近7天趋势' }));
  const trendBody = h('div', { class: 'growth-lines' });
  for (const line of [
    '自动自荐：近7天 0 · 持平',
    '互推发送：近7天 0 · 持平',
    '互推点击：近7天 0 · 持平',
    '相似带出：近7天 0 · 持平',
    '相似获得：近7天 0 · 持平',
    '助力：近7天 0 · 持平',
    '搜索分享：近7天 0 · 持平',
  ]) trendBody.append(h('div', { class: 'growth-line', text: line }));
  trend.append(trendBody);
  nodes.push(trend);

  const top = h('div', { class: 'growth-card' },
    h('div', { class: 'growth-card-title', text: '🏆 当前带量前三' }));
  const topBody = h('div', { class: 'growth-lines' });
  if (!all.length) {
    topBody.append(h('div', { class: 'growth-line', text: '暂无数据' }));
  } else {
    all.slice(0, 3).forEach((item, i) => {
      const g = item.growth || {};
      topBody.append(h('div', { class: 'growth-line', text: (i + 1) + '. ' + item.title + ' · 互推 ' + Number(g.mutual_click || 0) + ' / 相似带出 ' + Number(g.similar_out || 0) + ' / 相似获得 ' + Number(g.similar_in || 0) + ' / 助力 ' + Number(g.assist || 0) }));
    });
  }
  top.append(topBody);
  nodes.push(top);

  const recallCard = h('div', { class: 'growth-card' },
    h('div', { class: 'growth-card-title', text: '🔔 召回提醒' }),
    h('div', { class: 'growth-card-sub', text: '待召回对象：' + recall.length + '。点击条目切换对象后处理。' }));
  nodes.push(recallCard);
  for (const item of recall) {
    const first = growthIssuesFor(item)[0];
    const box = h('div', { class: 'growth-issue' },
      h('div', { class: 'growth-issue-title', text: (item.kind === 'channel' ? '📣 ' : '👥 ') + item.title }),
      h('div', { class: 'growth-issue-desc', text: first ? first.title + (first.desc ? ' · ' + first.desc : '') : '' }),
      h('button', {
        type: 'button', class: 'growth-issue-btn', text: '去处理',
        onclick: () => onSelect(item),
      }));
    nodes.push(box);
  }
  return nodes;
}

async function applyIndexing(chatId) {
  try {
    const r = await api('/api/webapp/growth/index', { method: 'POST', body: { chat_id: chatId } });
    notify(r.queued ? '已提交收录申请，并加入日常采集队列' : '已提交收录申请，等待审核');
    await loadGroups();
  } catch (err) {
    notify('提交失败：' + (err && err.message ? err.message : '请稍后重试'));
  }
}

function renderGroups() {
  const view = document.getElementById('view');
  const g = state.groups;
  const data = g.data || { bot: '', groups: [], authenticated: false, dims: {}, menu: {} };
  const all = Array.isArray(data.groups)
    ? data.groups.map((x) => ({
      chatId: Number(x.chat_id) || 0,
      title: String(x.title || '未命名'),
      username: x.username ? String(x.username) : '',
      kind: x.kind === 'channel' ? 'channel' : 'group',
      members: Number(x.members) || 0,
      onlineCount: Number(x.online_count) || 0,
      avgViews: Number(x.avg_views) || 0,
      indexed: !!x.indexed,
      botAdmin: !!x.bot_admin,
      submissionStatus: String(x.submission_status || ''),
      welcomeConfigured: !!x.welcome_configured,
      captchaEnabled: !!x.captcha_enabled,
      shieldWordsCount: Number(x.shield_words_count) || 0,
      timedAdsConfigured: !!x.timed_ads_configured,
      allowPublicIndex: !!x.allow_public_index,
      menuConfigured: !!x.menu_configured,
      safeMode: !!x.safe_mode,
      autoDeleteSecs: Number(x.auto_delete_secs) || 0,
      admin: true,
      selfRecommend: !!x.self_recommend,
      mutualPush: !!x.mutual_push,
      growth: x.growth && typeof x.growth === 'object' ? x.growth : {},
      securityPolicy: String(x.security_policy || ''),
      securityModules: x.security_modules && typeof x.security_modules === 'object' ? x.security_modules : {},
      createdAt: String(x.created_at || ''),
      updatedAt: String(x.updated_at || ''),
      pending: Number(x.pending) || 0,
      optimizable: Number(x.optimizable) || 0,
      triggerMode: String(x.trigger_mode || ''),
    }))
    : [];
  let selected = all.find((x) => x.chatId === Number(g.selectedChatId)) || all[0] || null;
  if (selected && Number(g.selectedChatId) !== selected.chatId) g.selectedChatId = selected.chatId;
  const issues = growthIssuesFor(selected);
  const growthTab = g.growthTab === 'items' ? 'items' : (g.growthTab === 'report' ? 'report' : 'overview');
  const nodes = [];

  // 顶部：添加按钮 + 群组/频道选择器（同一容器）
  const zone = h('div', { class: 'grp-zone' });
  zone.append(h('div', { class: 'grp-add-row' },
    h('button', {
      type: 'button', class: 'grp-add-btn primary', text: '添加到群组',
      onclick: () => {
        if (data.bot) openLink('https://t.me/' + data.bot + '?startgroup=add');
        else notify('请在 Telegram 中打开机器人后再添加到群组');
      },
    }),
    h('button', {
      type: 'button', class: 'grp-add-btn', text: '添加到频道',
      onclick: () => {
        if (data.bot) openLink('https://t.me/' + data.bot + '?startchannel=add');
        else notify('请在 Telegram 中打开机器人后再添加到频道');
      },
    })));
  const picker = h('div', { class: 'grp-picker' });
  if (!all.length) {
    picker.append(h('div', { class: 'empty', text: data.authenticated ? '还没有管理的群组或频道，点击上方按钮把机器人拉进去。' : '在 Telegram 中打开并授权后可查看你管理的群组与频道。' }));
  } else {
    for (const item of all) {
      const initial = Array.from(item.title)[0] || '';
      const kindLabel = item.kind === 'channel' ? '频道' : '群组';
      const countText = item.members > 0 ? ' · ' + fmtCount(item.members) + (item.kind === 'channel' ? ' 订阅者' : ' 成员') : '';
      const active = selected && item.chatId === selected.chatId;
      picker.append(h('button', {
        type: 'button',
        class: 'grp-pick' + (active ? ' active' : ''),
        'aria-pressed': String(!!active),
        onclick: () => { g.selectedChatId = item.chatId; renderGroups(); },
      },
        h('span', { class: 'grp-avatar', text: initial }),
        h('span', { class: 'grp-row-body' },
          h('div', { class: 'grp-row-title', text: item.title }),
          h('div', { class: 'grp-row-meta', text: kindLabel + countText }))));
    }
  }
  zone.append(picker);
  nodes.push(zone);

  // 下方：选中对象的经营概览 / 增长事项
  const gtabs = h('div', { class: 'growth-tabs', role: 'tablist', 'aria-label': '增长视图' });
  for (const [code, label] of [['overview', '经营概览'], ['items', '增长事项 ' + issues.length], ['report', '增长报表']]) {
    gtabs.append(h('button', {
      type: 'button',
      class: 'growth-tab' + (growthTab === code ? ' active' : ''),
      role: 'tab',
      'aria-selected': String(growthTab === code),
      text: label,
      onclick: () => { if (growthTab === code) return; g.growthTab = code; renderGroups(); },
    }));
  }
  nodes.push(gtabs);

  if (growthTab === 'report') {
    nodes.push(...growthReportNodes(all, selected, (item) => {
      g.selectedChatId = item.chatId;
      g.growthTab = 'items';
      renderGroups();
    }));
  } else if (growthTab === 'overview') {
    if (!selected) {
      nodes.push(h('div', { class: 'growth-card growth-empty-center' },
        h('div', { class: 'growth-empty-text', text: '请先添加群组或频道' })));
    } else {
      const title = (selected.kind === 'channel' ? '📣 ' : '👥 ') + selected.title;
      const card = h('div', { class: 'growth-card' },
        h('div', { class: 'growth-card-title', text: title }));
      const body = h('div', { class: 'growth-lines' });
      for (const line of growthOverviewLines(selected)) {
        body.append(h('div', { class: 'growth-line', text: line }));
      }
      card.append(body);
      if (!selected.indexed) {
        const pending = selected.submissionStatus === 'pending';
        card.append(h('button', {
          type: 'button',
          class: 'growth-issue-btn',
          disabled: pending,
          text: pending ? '⏳ 收录审核中' : (selected.submissionStatus === 'rejected' ? '重新申请收录' : '📥 申请收录'),
          onclick: () => applyIndexing(selected.chatId),
        }));
      }
      nodes.push(card);
    }
  } else {
    if (!selected) {
      nodes.push(h('div', { class: 'growth-card growth-empty-center' },
        h('div', { class: 'growth-empty-text', text: '请先添加群组或频道' })));
    } else if (!issues.length) {
      nodes.push(h('div', { class: 'growth-card' },
        h('div', { class: 'growth-card-title', text: '增长事项' }),
        h('div', { class: 'growth-card-sub', text: '暂无增长事项，当前功能均已开启。' })));
    } else if (selected.kind === 'group') {
      const panelIssues = issues.filter((i) => !i.focusSecurity);
      const secIssue = issues.find((i) => i.focusSecurity);
      const panelCard = h('div', { class: 'growth-card' },
        h('div', { class: 'growth-card-title', text: '🚀 当前增长面板' }));
      const panelBody = h('div', { class: 'growth-lines' });
      for (const line of panelIssues) {
        panelBody.append(h('div', { class: 'growth-line', text: line.title }));
        if (line.growthKey) {
          panelBody.append(h('button', {
            type: 'button', class: 'growth-issue-btn', text: line.action,
            onclick: () => toggleGrowthAction(selected.chatId, line.growthKey, !!line.growthValue, line.action),
          }));
        } else if (line.applyIndex) {
          panelBody.append(h('button', {
            type: 'button', class: 'growth-issue-btn', text: line.action,
            onclick: () => applyIndexing(selected.chatId),
          }));
        }
      }
      panelCard.append(panelBody);
      nodes.push(panelCard);
      if (secIssue) {
        const box = h('div', { class: 'growth-issue' },
          h('div', { class: 'growth-issue-title', text: secIssue.title }),
          h('div', { class: 'growth-issue-desc', text: secIssue.desc }),
          h('button', {
            type: 'button', class: 'growth-issue-btn', text: secIssue.action,
            onclick: () => {
              g.growthTab = 'overview';
              g.configOpen = true;
              g.configActive = 'security';
              renderGroups();
              window.setTimeout(() => {
                const el = document.querySelector('.group-config-head');
                if (el) el.scrollIntoView({ behavior: 'smooth', block: 'start' });
              }, 30);
            },
          }));
        nodes.push(box);
      }
    } else {
      nodes.push(h('div', { class: 'growth-card' },
        h('div', { class: 'growth-card-title', text: '增长事项' }),
        h('div', { class: 'growth-card-sub', text: '以下事项待完善，完成后将转入经营概览。' })));
      for (const issue of issues) {
        const box = h('div', { class: 'growth-issue' },
          h('div', { class: 'growth-issue-title', text: issue.title }),
          h('div', { class: 'growth-issue-desc', text: issue.desc }));
        if (issue.action) {
          box.append(h('button', {
            type: 'button', class: 'growth-issue-btn', text: issue.action,
            onclick: () => {
              if (issue.focusSecurity) {
                g.growthTab = 'overview';
                g.configOpen = true;
                g.configActive = 'security';
                renderGroups();
                window.setTimeout(() => {
                  const el = document.querySelector('.group-config-head');
                  if (el) el.scrollIntoView({ behavior: 'smooth', block: 'start' });
                }, 30);
                return;
              }
              if (issue.growthKey) {
                toggleGrowthAction(selected.chatId, issue.growthKey, !!issue.growthValue, issue.action);
                return;
              }
              if (data.bot) openLink('https://t.me/' + data.bot);
              else notify('请在 Bot 中处理：' + issue.title);
            },
          }));
        }
        nodes.push(box);
      }
    }
  }

  // 群组配置折叠容器（位于经营概览 / 增长事项下方）
  if (selected && selected.kind === 'group') {
    const current = GROUP_SECURITY_STRATEGIES.find((s) => s.code === selected.securityPolicy);
    nodes.push(h('button', {
      type: 'button',
      class: 'group-config-head',
      'aria-expanded': String(!!g.configOpen),
      onclick: () => { g.configOpen = !g.configOpen; renderGroups(); },
    },
      h('span', { class: 'group-config-title', text: '群组配置' }),
      h('span', { class: 'group-config-state' + (current ? ' on' : ''), text: current ? '已配置 · ' + current.title : '未配置' }),
      h('span', { class: 'group-config-caret', text: g.configOpen ? '▴' : '▾' })));

    if (g.configOpen) {
      const panel = h('div', { class: 'group-config-panel' });
      const stratRow = h('div', { class: 'config-strategies' });
      for (const strat of GROUP_SECURITY_STRATEGIES) {
        const active = selected.securityPolicy === strat.code;
        stratRow.append(h('button', {
          type: 'button',
          class: 'config-strategy-btn' + (active ? ' active' : ''),
          text: strat.icon + ' ' + strat.title,
          title: strat.desc,
          onclick: () => { if (!active) applyGroupPolicy(selected.chatId, strat.code); },
        }));
      }
      panel.append(stratRow);

      const split = h('div', { class: 'config-split' });
      const menu = h('div', { class: 'config-menu' });
      for (const mod of groupModuleItems(selected)) {
        const active = g.configActive === mod.key;
        menu.append(h('button', {
          type: 'button',
          class: 'growth-module' + (mod.on ? ' on' : '') + (active ? ' selected' : ''),
          text: mod.icon + ' ' + mod.label,
          onclick: () => { g.configActive = mod.key; renderGroups(); },
        }));
      }
      menu.append(h('button', {
        type: 'button', class: 'growth-module action', text: '↩️ 返回群组列表',
        onclick: () => {
          g.configOpen = false;
          renderGroups();
          const zone = document.querySelector('.grp-zone');
          if (zone) zone.scrollIntoView({ behavior: 'smooth', block: 'start' });
        },
      }));
      const detail = h('div', { class: 'config-detail' });
      const activeKey = g.configActive || 'security';
      const def = GROUP_CONFIG_DETAILS[activeKey];
      if (def) {
        detail.append(h('div', { class: 'config-detail-title', text: def.title }));
        const list = h('div', { class: 'config-detail-list' });
        for (const sub of def.items) {
          const selKey = selected.chatId + ':' + activeKey + ':' + sub;
          const on = !!(g.configSel && g.configSel[selKey]);
          list.append(h('button', {
            type: 'button',
            class: 'config-detail-item' + (on ? ' on' : ''),
            text: (on ? '✅ ' : '▫️ ') + sub,
            onclick: () => {
              g.configSel = g.configSel || {};
              g.configSel[selKey] = !on;
              renderGroups();
            },
          }));
        }
        detail.append(list);
      } else {
        detail.append(h('div', { class: 'config-detail-empty', text: '该配置项内容待补充。' }));
      }
      split.append(menu, detail);
      panel.append(split);
      nodes.push(panel);
    }

    for (const cfg of GROUP_EXTRA_CONFIGS) {
      const extraOpen = !!(g.configExtraOpen && g.configExtraOpen[cfg.key]);
      const on = groupExtraConfigOn(selected, cfg.key);
      nodes.push(h('button', {
        type: 'button',
        class: 'group-config-head',
        'aria-expanded': String(extraOpen),
        onclick: () => {
          g.configExtraOpen = g.configExtraOpen || {};
          g.configExtraOpen[cfg.key] = !extraOpen;
          renderGroups();
        },
      },
        h('span', { class: 'group-config-title', text: cfg.title }),
        h('span', { class: 'group-config-state' + (on ? ' on' : ''), text: on ? '已配置' : '未配置' }),
        h('span', { class: 'group-config-caret', text: extraOpen ? '▴' : '▾' })));
      if (extraOpen) {
        nodes.push(h('div', { class: 'group-config-panel' },
          h('div', { class: 'config-detail-empty', text: '该配置项内容待补充。' })));
      }
    }
  }

  // 频道运营折叠容器（仅频道；与群组配置同构，追加在群组配置之外）
  if (selected && selected.kind === 'channel') {
    const chOpen = !!g.configChannelOpen;
    const chActive = g.configChannelActive || 'exposure';
    nodes.push(h('button', {
      type: 'button',
      class: 'group-config-head',
      'aria-expanded': String(chOpen),
      onclick: () => { g.configChannelOpen = !chOpen; renderGroups(); },
    },
      h('span', { class: 'group-config-title', text: '频道运营' }),
      h('span', { class: 'group-config-state' + (selected.indexed ? ' on' : ''), text: selected.indexed ? '已收录 · 可运营' : '待申请收录' }),
      h('span', { class: 'group-config-caret', text: chOpen ? '▴' : '▾' })));

    if (chOpen) {
      const panel = h('div', { class: 'group-config-panel' });
      const split = h('div', { class: 'config-split' });
      const menu = h('div', { class: 'config-menu' });
      for (const [key, def] of Object.entries(CHANNEL_CONFIG_DETAILS)) {
        menu.append(h('button', {
          type: 'button',
          class: 'growth-module' + (chActive === key ? ' selected' : ''),
          text: def.title,
          onclick: () => { g.configChannelActive = key; renderGroups(); },
        }));
      }
      menu.append(h('button', {
        type: 'button', class: 'growth-module action', text: '↩️ 返回群组列表',
        onclick: () => {
          g.configChannelOpen = false;
          renderGroups();
          const zone = document.querySelector('.grp-zone');
          if (zone) zone.scrollIntoView({ behavior: 'smooth', block: 'start' });
        },
      }));
      const detail = h('div', { class: 'config-detail' });
      const def = CHANNEL_CONFIG_DETAILS[chActive];
      if (def) {
        detail.append(h('div', { class: 'config-detail-title', text: def.title }));
        const list = h('div', { class: 'config-detail-list' });
        for (const sub of def.items) {
          const selKey = selected.chatId + ':channel:' + chActive + ':' + sub;
          const on = !!(g.configSel && g.configSel[selKey]);
          list.append(h('button', {
            type: 'button',
            class: 'config-detail-item' + (on ? ' on' : ''),
            text: (on ? '✅ ' : '▫️ ') + sub,
            onclick: () => {
              g.configSel = g.configSel || {};
              g.configSel[selKey] = !on;
              renderGroups();
            },
          }));
        }
        detail.append(list);
      }
      split.append(menu, detail);
      panel.append(split);
      nodes.push(panel);
    }
  }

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
  let meResp = null;
  let tasksResp = null;
  try {
    if (initData) {
      [meResp, tasksResp] = await Promise.all([
        api('/api/webapp/me').catch(() => null),
        api('/api/webapp/tasks').catch(() => null),
      ]);
    }
  } catch (_) { /* ignore */ }
  if (state.nav !== 'me') return;
  state.me.loaded = true;
  state.me.walletResp = meResp;
  state.me.tasks = tasksResp && Array.isArray(tasksResp.tasks) ? tasksResp.tasks : [];
  const summary = meResp && meResp.summary ? meResp.summary : null;
  state.me.groupsCount = summary
    ? Number(summary.groups || 0) + Number(summary.channels || 0)
    : 0;
  state.me.bot = meResp && meResp.bot_username ? String(meResp.bot_username).replace(/^@/, '') : '';
  renderMe();
}
function meRow(icon, iconClass, title, meta, onClick) {
  return h('button', { type: 'button', class: 'me-row', onclick: onClick },
    h('span', { class: `me-row-ic ${iconClass}`, text: icon }),
    h('span', { class: 'me-row-title', text: title }),
    meta ? h('span', { class: 'me-row-meta', text: meta }) : null,
    h('span', { class: 'chev', text: '›' }));
}

function renderMe() {
  const view = document.getElementById('view');
  if (state.me.page === 'invite') { view.replaceChildren(...renderInvitePageNodes()); return; }
  if (state.me.page === 'tasks') { view.replaceChildren(...renderTasksPageNodes()); return; }
  if (state.me.page === 'favorites') { view.replaceChildren(...renderFavoritesPageNodes()); return; }
  if (state.me.page === 'bots') { view.replaceChildren(...renderBotsPageNodes()); return; }
  const user = tgUser();
  const displayName = user
    ? ([user.first_name, user.last_name].filter(Boolean).join(' ') || 'Telegram 用户')
    : BRAND.name + '用户';
  const handle = user && user.username ? `@${user.username}` : '未登录 Telegram';
  const avatarUrl = user && user.photo_url ? safeUrl(user.photo_url) : null;
  const initial = Array.from(displayName)[0] || '👤';
  const avatar = h('span', { class: 'me-avatar' },
    avatarUrl ? h('img', { src: avatarUrl, alt: '' }) : initial);

  const wallet = state.me.walletResp && state.me.walletResp.wallet ? state.me.walletResp.wallet : null;
  const totalCents = wallet
    ? (Number(wallet.ad_balance_cents) || 0) + (Number(wallet.earning_balance_cents) || 0)
    : 0;
  const shown = state.me.showBalance ? usdt(totalCents) : '****';

  const nodes = [];

  nodes.push(h('div', { class: 'me-profile' },
    avatar,
    h('div', { class: 'me-profile-body' },
      h('div', { class: 'me-name', text: displayName }),
      h('div', { class: 'me-handle', text: handle })),
    h('button', {
      type: 'button', class: 'me-profile-btn', text: '资料 ›',
      onclick: () => notify(user && user.username ? `Telegram 账号：@${user.username}` : '请在 Telegram 内打开以查看资料'),
    })));

  nodes.push(h('section', { class: 'me-asset' },
    h('div', { class: 'me-asset-top' },
      h('div', { class: 'me-asset-label', text: '账户总资产' }),
      h('button', {
        type: 'button',
        class: 'me-asset-eye',
        text: state.me.showBalance ? '👁' : '🙈',
        'aria-label': state.me.showBalance ? '隐藏金额' : '显示金额',
        onclick: () => { state.me.showBalance = !state.me.showBalance; renderMe(); },
      })),
    h('div', { class: 'me-asset-value' },
      h('span', { text: shown }),
      h('small', { text: 'USDT' })),
    h('div', { class: 'me-asset-divider' }),
    h('div', { class: 'me-asset-links' },
      h('button', {
        type: 'button', class: 'me-asset-link',
        onclick: () => {
          state.me.assetOpen = !state.me.assetOpen;
          renderMe();
          if (state.me.assetOpen) {
            const el = document.getElementById('me-wallet-panel');
            if (el) el.scrollIntoView({ behavior: 'smooth', block: 'start' });
          }
        },
      }, h('span', { text: '资产中心' }), h('span', { class: 'chev', text: '›' })),
      h('button', {
        type: 'button', class: 'me-asset-link',
        onclick: () => { state.me.page = 'invite'; renderMe(); window.scrollTo({ top: 0 }); },
      }, h('span', { text: '邀请收益' }), h('span', { class: 'chev', text: '›' })))));

  nodes.push(h('div', { class: 'me-section-title', text: '经营工具' }));
  const meToolsBox = h('div', { class: 'growth-tools' });
  for (const [icon, title, meta, guide] of [
    ['📈', '营销中心', '广告投放', '请在 Bot 中打开「我的 → 营销中心」。'],
    ['📖', 'Botgram', '客服与经营', '请在 Bot 中打开「我的 → 增长台 → Botgram变现」。'],
  ]) {
    meToolsBox.append(h('button', {
      type: 'button', class: 'growth-tool',
      onclick: () => {
        if (state.me.bot) openLink('https://t.me/' + state.me.bot);
        else notify(guide);
      },
    },
      h('span', { class: 'growth-tool-ic', text: icon }),
      h('span', { class: 'growth-tool-title', text: title }),
      h('span', { class: 'growth-tool-meta' }, h('span', { text: meta }), h('span', { class: 'chev', text: '›' }))));
  }
  nodes.push(meToolsBox);

  nodes.push(h('div', { class: 'me-section-title', text: '个人工具' }));
  nodes.push(h('div', { class: 'me-list-card' },
    meRow('⭐', 'ic-purple', '我的收藏', `${loadFavorites().length} 个收藏`, () => { state.me.page = 'favorites'; renderMe(); window.scrollTo({ top: 0 }); }),
    meRow('🔔', 'ic-blue', '情报与提醒', state.me.digest ? '已订阅' : '未订阅', () => {
      state.me.digest = !state.me.digest;
      saveFlag('sousou_daily_digest', state.me.digest);
      renderMe();
    })));

  nodes.push(h('div', { class: 'me-section-title', text: '管理与活动' }));
  nodes.push(h('div', { class: 'me-list-card' },
    meRow('👥', 'ic-teal', '我的群频道', `${state.me.groupsCount} 个`, () => switchNav('groups')),
    meRow('📈', 'ic-green', '增长台', Number((state.me.walletResp && state.me.walletResp.summary || {}).recall_count || 0) + ' 项建议', () => switchNav('groups')),
    meRow('👤', 'ic-blue', '邀请中心', state.me.walletResp && state.me.walletResp.wallet ? money(state.me.walletResp.wallet.earning_balance_cents) : '邀请奖励', () => {
      state.me.page = 'invite'; renderMe(); window.scrollTo({ top: 0 });
    }),
    meRow('📋', 'ic-purple', '任务中心', (state.me.tasks.length ? `${state.me.tasks.length} 条` : '搜索记录'), () => {
      state.me.page = 'tasks'; renderMe(); window.scrollTo({ top: 0 });
    }),
    meRow('🤖', 'ic-blue', '我的机器人', (state.me.botsData && Array.isArray(state.me.bots) && state.me.bots.length ? `${state.me.bots.length} 个` : '自建子 Bot'), () => {
      state.me.page = 'bots'; renderMe(); window.scrollTo({ top: 0 });
    })));

  const recentKw = state.recent && state.recent.length ? state.recent[0] : '高清';
  nodes.push(h('div', { class: 'me-section-title', text: '继续浏览' }));
  nodes.push(h('div', { class: 'me-list-card' },
    meRow('🔎', 'ic-blue', recentKw, '搜索', () => runSearch(recentKw))));

  if (state.me.assetOpen) {
    nodes.push(h('div', { class: 'me-section-title', id: 'me-wallet-panel', text: '资产中心' }));
    nodes.push(...buildWalletNodes(state.me.walletResp));
  }

  view.replaceChildren(...nodes);
}

// ---------------------------------------------------------------------------
// 我的 · 子页面（邀请中心 / 任务中心 / 我的收藏）
// ---------------------------------------------------------------------------

function meSubpageHeader(title, sub) {
  return h('div', { class: 'me-profile' },
    h('button', {
      type: 'button', class: 'me-profile-btn', text: '‹ 返回',
      onclick: () => { state.me.page = ''; renderMe(); window.scrollTo({ top: 0 }); },
    }),
    h('div', { class: 'me-profile-body' },
      h('div', { class: 'me-name', text: title }),
      sub ? h('div', { class: 'me-handle', text: sub }) : null));
}

async function ensureInviteLink() {
  if (state.me.inviteLink || state.me.inviteLoading || !initData) return;
  state.me.inviteLoading = true;
  try {
    const res = await api('/api/webapp/invite-link');
    if (res && res.link) state.me.inviteLink = res.link;
  } catch (_) { /* stay empty; user can retry by reopening */ }
  state.me.inviteLoading = false;
  if (state.me.page === 'invite') renderMe();
}

function renderInvitePageNodes() {
  const link = state.me.inviteLink || '';
  if (!link) ensureInviteLink();
  const shareText = `来${BRAND.name}搜索，发现更多频道与群组`;
  const nodes = [meSubpageHeader('邀请中心', '邀请好友加入搜索，持续获得奖励')];
  const card = h('section', { class: 'growth-card' },
    h('div', { class: 'growth-card-title', text: '💌 我的邀请链接' }),
    link
      ? h('div', { class: 'wallet-note', style: 'word-break:break-all;margin-top:8px', text: link })
      : h('div', { class: 'growth-card-sub', text: initData ? '正在生成专属邀请链接…' : '请在 Telegram 内打开以生成专属邀请链接。' }));
  if (link) {
    card.append(h('div', { style: 'display:flex;gap:8px;margin-top:10px;flex-wrap:wrap' },
      h('button', {
        type: 'button', class: 'wallet-btn primary', text: '📋 复制链接',
        onclick: async () => {
          try { await navigator.clipboard.writeText(link); notify('邀请链接已复制'); }
          catch (_) { notify(link); }
        },
      }),
      h('button', {
        type: 'button', class: 'wallet-btn', text: '📨 分享到 Telegram',
        onclick: () => openLink(`https://t.me/share/url?url=${encodeURIComponent(link)}&text=${encodeURIComponent(shareText)}`),
      }),
      h('button', {
        type: 'button', class: 'wallet-btn', text: '𝕏 分享到 X',
        onclick: () => openLink(`https://twitter.com/intent/tweet?url=${encodeURIComponent(link)}&text=${encodeURIComponent(shareText)}`),
      })));
  }
  nodes.push(card);
  nodes.push(h('section', { class: 'growth-card' },
    h('div', { class: 'growth-card-title', text: '🎁 奖励规则' }),
    h('div', { class: 'growth-card-sub', text: '• 每邀请 1 位有效好友，获得分享奖励\n• 好友产生有效搜索，持续获得搜索奖励\n• 奖励计入收益余额，可在资产中心查看与申请提现\n• 虚假用户或刷量将被取消违规收益' })));
  const wallet = state.me.walletResp && state.me.walletResp.wallet ? state.me.walletResp.wallet : null;
  nodes.push(h('section', { class: 'wallet-card' },
    h('div', { class: 'wallet-card-label', text: '群主收益余额' }),
    h('div', { class: 'wallet-card-value', text: money(wallet ? wallet.earning_balance_cents : 0) }),
    h('div', { class: 'wallet-card-sub', text: '邀请与搜索奖励统一结算至收益余额' })));
  return nodes;
}

const TASK_STATUS = { done: '已完成', failed: '失败', running: '进行中', queued: '排队中' };

function renderTasksPageNodes() {
  const nodes = [meSubpageHeader('任务中心', '你的关键词搜索任务状态')];
  if (!initData) {
    nodes.push(h('section', { class: 'growth-card' },
      h('div', { class: 'growth-card-sub', text: '请在 Telegram 内打开查看搜索任务。' })));
    return nodes;
  }
  const tasks = Array.isArray(state.me.tasks) ? state.me.tasks : [];
  if (!tasks.length) {
    nodes.push(h('section', { class: 'growth-card' },
      h('div', { class: 'growth-card-title', text: '📋 暂无搜索任务' }),
      h('div', { class: 'growth-card-sub', text: '在首页搜索关键词后，这里会记录任务状态、结果数与耗时。' })));
    return nodes;
  }
  const list = h('div', { class: 'me-list-card' });
  for (const t of tasks) {
    const meta = `${TASK_STATUS[t.status] || t.status || '—'} · ${Number(t.result_count) || 0} 条 · ${Number(t.latency_ms) || 0}ms`;
    list.append(meRow('🔎', 'ic-blue', t.keyword || '未命名搜索', meta, () => runSearch(t.keyword || '')));
  }
  nodes.push(h('div', { class: 'me-section-title', text: `最近 ${tasks.length} 条` }));
  nodes.push(list);
  return nodes;
}

function confirmAction(message) {
  return new Promise((resolve) => {
    if (tg && tg.showConfirm) tg.showConfirm(message, (ok) => resolve(Boolean(ok)));
    else resolve(window.confirm(message));
  });
}

async function loadMyBots() {
  if (!initData) {
    state.me.botsData = { authenticated: false, bots: [] };
    state.me.bots = [];
    return;
  }
  try {
    const data = await api('/api/webapp/bots');
    state.me.botsData = data;
    state.me.bots = Array.isArray(data.bots) ? data.bots : [];
  } catch (err) {
    state.me.botsData = { error: err.message || '加载失败', bots: [] };
    state.me.bots = [];
  }
}

function renderBotsPageNodes() {
  const nodes = [meSubpageHeader('我的机器人', '通过系统 BOT 首页的「克隆机器人」创建；共用同一套菜单、搜索与钱包')];
  if (!initData) {
    nodes.push(h('section', { class: 'growth-card' },
      h('div', { class: 'growth-card-sub', text: '请在 Telegram 内打开后管理你的机器人。' })));
    return nodes;
  }
  if (!state.me.botsData && !state.me.botsLoading) {
    state.me.botsLoading = true;
    loadMyBots().finally(() => {
      state.me.botsLoading = false;
      if (state.me.page === 'bots') renderMe();
    });
  }
  if (!state.me.botsData) {
    nodes.push(loadingNode('正在加载我的机器人…'));
    return nodes;
  }
  const data = state.me.botsData;
  if (data.error) {
    nodes.push(h('section', { class: 'growth-card' },
      h('div', { class: 'growth-card-title', text: '加载失败' }),
      h('div', { class: 'growth-card-sub', text: data.error })));
    return nodes;
  }
  const keywords = Array.isArray(data.name_keywords) ? data.name_keywords.filter(Boolean) : [];
  const keywordHint = keywords.length ? keywords.map((k) => `「${k}」`).join(' 或 ') : '品牌关键词';
    const maxPerUser = Number(data.max_per_user) || 3;
  const bots = Array.isArray(data.bots) ? data.bots : [];

  const openBtn = h('button', { type: 'button', class: 'wallet-btn primary', text: '🤖 打开系统 Bot 创建克隆机器人' });
  openBtn.addEventListener('click', () => {
    if (state.me.bot) openLink('https://t.me/' + state.me.bot);
    else notify('请从系统 Bot 内打开本页面');
  });
  nodes.push(h('section', { class: 'growth-card' },
    h('div', { class: 'growth-card-title', text: '🤖 创建克隆机器人' }),
    h('div', { class: 'growth-card-sub', text: `Token 授权只能在系统 BOT 对话中完成：打开 Bot → 首页最后一行「克隆机器人」→ 发送 @BotFather 的 Token。成功后将自动初始化名称（须包含 ${keywordHint}）与签名，并推送使用规则；你即成为该 BOT 的受益人，享有渠道收益分成。每个用户最多 ${maxPerUser} 个。` }),
    h('div', { style: 'margin-top:12px' }, openBtn)));

  if (!bots.length) {
    nodes.push(h('section', { class: 'growth-card growth-empty-center' },
      h('div', { class: 'growth-card-title', text: '🤖 还没有克隆机器人' }),
      h('div', { class: 'growth-card-sub', text: '在系统 BOT 首页「克隆机器人」创建后，你会成为该 BOT 的受益人，搜索、收录和推广都与主 Bot 共用同一套能力。' })));
    return nodes;
  }

  nodes.push(h('div', { class: 'me-section-title', text: `已创建 ${bots.length} 个` }));
  for (const b of bots) {
    const nameEdit = h('input', {
      class: 'wallet-input', type: 'text', value: b.bot_name || '', maxlength: '64',
      'aria-label': `@${b.bot_username} 名称`,
    });
    const saveBtn = h('button', { type: 'button', class: 'wallet-btn', text: '保存名称' });
    saveBtn.addEventListener('click', async () => {
      saveBtn.disabled = true;
      try {
        await api(`/api/webapp/bots/${encodeURIComponent(b.bot_username)}/name`, {
          method: 'POST', body: JSON.stringify({ name: nameEdit.value.trim() }),
        });
        notify('名称已保存并同步到 Telegram');
        await loadMyBots();
        renderMe();
      } catch (err) {
        notify(err.message || '保存失败');
      } finally {
        saveBtn.disabled = false;
      }
    });
    const toggleBtn = h('button', {
      type: 'button', class: 'wallet-btn', text: b.is_active ? '停用' : '启用',
    });
    toggleBtn.addEventListener('click', async () => {
      toggleBtn.disabled = true;
      try {
        await api(`/api/webapp/bots/${encodeURIComponent(b.bot_username)}/active`, {
          method: 'POST', body: JSON.stringify({ active: !b.is_active }),
        });
        await loadMyBots();
        renderMe();
      } catch (err) {
        notify(err.message || '操作失败');
      } finally {
        toggleBtn.disabled = false;
      }
    });
    const delBtn = h('button', { type: 'button', class: 'wallet-btn', text: '解除绑定' });
    delBtn.addEventListener('click', async () => {
      const ok = await confirmAction(`解除 @${b.bot_username} 的绑定？该 Bot 将立即停止运行，但不会删除 Telegram 上的 Bot。`);
      if (!ok) return;
      delBtn.disabled = true;
      try {
        await api(`/api/webapp/bots/${encodeURIComponent(b.bot_username)}`, { method: 'DELETE' });
        await loadMyBots();
        notify('已解除绑定');
        renderMe();
      } catch (err) {
        notify(err.message || '解除失败');
      } finally {
        delBtn.disabled = false;
      }
    });
    const status = !b.is_active
      ? '已停用'
      : (b.profile_aligned ? (b.revenue_enabled ? '运行中' : '资料待恢复') : `资料未对齐${(b.profile_drift || []).length ? '：' + b.profile_drift.join(' / ') : ''}`);
    const statusColor = !b.is_active ? '#8194a8' : (b.profile_aligned ? '#4ade80' : '#f87171');
    nodes.push(h('section', { class: 'growth-card' },
      h('div', { class: 'growth-card-title' },
        h('button', {
          type: 'button', class: 'me-row', style: 'display:inline;padding:0;background:none;border:0;color:inherit;font:inherit;cursor:pointer',
          text: b.bot_name || `@${b.bot_username}`,
          onclick: () => openLink(`https://t.me/${b.bot_username}`),
        })),
      h('div', { class: 'growth-card-sub', style: 'display:flex;gap:8px;flex-wrap:wrap;align-items:center' },
        h('span', { text: `@${b.bot_username}` }),
        h('span', { text: b.token_masked || '' }),
        h('span', { style: `color:${statusColor}`, text: status }),
        h('span', { text: `查询 ${Number(b.total_queries) || 0}` })),
      h('div', { style: 'display:flex;gap:8px;margin-top:10px;flex-wrap:wrap' }, nameEdit, saveBtn),
      h('div', { style: 'display:flex;gap:8px;margin-top:8px;flex-wrap:wrap' }, toggleBtn, delBtn),
      b.profile_aligned ? null : h('div', { class: 'wallet-note', text: '请恢复包含品牌关键词的名称与平台模板简介/描述，或点击「保存名称」重新同步；未对齐期间收益能力暂停。' })));
  }
  return nodes;
}

function renderFavoritesPageNodes() {
  const nodes = [meSubpageHeader('我的收藏', '保存在本机的搜索结果收藏')];
  const favs = loadFavorites();
  if (!favs.length) {
    nodes.push(h('section', { class: 'growth-card' },
      h('div', { class: 'growth-card-title', text: '⭐ 暂无收藏' }),
      h('div', { class: 'growth-card-sub', text: '在视频结果卡片上点击「☆ 收藏」，就会出现在这里。' })));
    return nodes;
  }
  const list = h('div', { class: 'me-list-card' });
  for (const f of favs) {
    const row = h('div', { class: 'me-row', style: 'display:flex;align-items:center;gap:8px' });
    const openBtn = h('button', {
      type: 'button',
      style: 'flex:1;min-width:0;display:flex;align-items:center;gap:10px;background:none;border:0;color:inherit;text-align:left;padding:0;font:inherit',
      onclick: () => { const url = safeUrl(f.url); if (url) openLink(url); else notify('该收藏没有可用链接'); },
    },
      h('span', { class: 'me-row-ic ic-purple', text: '⭐' }),
      h('span', { class: 'me-row-title', style: 'overflow:hidden;text-overflow:ellipsis;white-space:nowrap', text: f.title || '未命名收藏' }),
      h('span', { class: 'me-row-meta', text: KIND_LABELS[f.doc_kind] || f.doc_kind || '' }));
    const delBtn = h('button', {
      type: 'button', class: 'wallet-btn', text: '移除',
      onclick: () => { removeFavoriteDoc(f.doc_id); renderMe(); },
    });
    row.append(openBtn, delBtn);
    list.append(row);
  }
  nodes.push(list);
  return nodes;
}

// ---------------------------------------------------------------------------
// 钱包 / 充值面板（资产中心展开）
// ---------------------------------------------------------------------------

const PAY_STATUS = { created: '已创建', pending: '待支付', paid: '已支付', expired: '已过期', failed: '失败' };

function buildWalletNodes(r) {
  const nodes = [];
  if (!r) {
    nodes.push(h('section', { class: 'wallet-section' },
      h('p', { class: 'wallet-note', text: '请在 Telegram 内打开后使用钱包与充值。' })));
    return nodes;
  }
  const w = r.wallet || {};
  const p = r.provider;
  const orders = r.orders || [];

  nodes.push(h('section', { class: 'wallet-card' },
    h('div', { class: 'wallet-card-label', text: '广告推广金余额' }),
    h('div', { class: 'wallet-card-value', text: money(w.ad_balance_cents) }),
    h('div', { class: 'wallet-card-sub', text: `群主收益 ${money(w.earning_balance_cents)} · 累计充值 ${money(w.total_recharged_cents)}` })));

  if (p) {
    const quick = h('div', { class: 'wallet-quick' });
    for (const cents of [1000, 5000, 10000]) {
      quick.append(h('button', { type: 'button', class: 'wallet-btn', text: money(cents), onclick: () => createWalletOrder(cents) }));
    }
    const input = h('input', {
      class: 'wallet-input', type: 'number', step: '0.01',
      min: String(p.min_cents / 100), max: String(p.max_cents / 100),
      placeholder: `自定义金额（${money(p.min_cents)} – ${money(p.max_cents)}）`,
    });
    const custom = h('button', {
      type: 'button', class: 'wallet-btn primary', text: '充值',
      onclick: () => {
        const value = parseFloat(input.value);
        if (!Number.isFinite(value) || value <= 0) return notify('请输入正确的充值金额');
        createWalletOrder(Math.round(value * 100));
      },
    });
    nodes.push(h('section', { class: 'wallet-section' },
      h('h3', { text: '充值推广金' }),
      quick,
      h('div', { class: 'wallet-custom' }, input, custom),
      h('p', { class: 'wallet-note', text: `${String(p.token || '').toUpperCase()} / ${p.network} · 支付成功后自动到账` })));
  } else {
    nodes.push(h('section', { class: 'wallet-section' },
      h('p', { class: 'wallet-note', text: '当前实例未启用在线支付，请联系管理员充值。' })));
  }

  if (orders.length) {
    const list = h('div', { class: 'wallet-orders' });
    for (const o of orders) {
      list.append(h('div', { class: 'wallet-order' },
        h('div', { class: 'wallet-order-main' },
          h('span', { class: 'wallet-order-id', text: o.order_id }),
          h('span', { class: `wallet-status ${o.status}`, text: PAY_STATUS[o.status] || o.status })),
        h('div', { class: 'wallet-order-sub', text: `${money(o.amount_cents)} · ${new Date(o.created_at).toLocaleString()}` })));
    }
    nodes.push(h('section', { class: 'wallet-section' },
      h('h3', { text: '最近订单' }), list));
  }

  nodes.push(h('button', { type: 'button', class: 'wallet-refresh', text: '刷新', onclick: loadMe }));
  return nodes;
}

async function createWalletOrder(cents) {
  try {
    const r = await api('/api/webapp/wallet/order', {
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
    state.contentSub = '';
    state.hotMenuOpen = false;
    state.hotSeq++;
    state.rankSeq++;
    state.reqSeq++;
    window.scrollTo({ top: 0 });
    renderHome();
  });
}

for (const item of document.querySelectorAll('#bottom-nav .nav-item')) {
  item.addEventListener('click', () => switchNav(item.dataset.nav));
}

async function boot() {
  await loadBrand();
  try {
    const incoming = new URLSearchParams(location.search).get('traffic_token');
    if (incoming && initData) {
      await api('/api/traffic/open', { method: 'POST', body: JSON.stringify({ token: incoming }) });
    }
  } catch (_) { /* non-blocking visit attribution */ }
  updateChrome();
  renderHome();
}
boot();







