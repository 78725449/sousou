// 猫探 Mini App：首页「正在发生」热点 + 搜索（综合/8 类筛选/最新/未成年过滤）+ 发现 / 群管 / 我的。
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
  { code: 'yesterday', label: '昨天' },
  { code: '3d', label: '近三天' },
  { code: '7d', label: '近七天' },
  { code: 'month', label: '当月' },
];

const SEGMENTS = ['hot', 'video', 'group', 'channel', 'content'];
const SEG_LABELS = { video: '视频', group: '群组', channel: '频道', content: '内容' };

const SEARCH_CHIPS = [
  { code: 'all', label: '综合' },
  { code: 'channel', label: '频道' },
  { code: 'group', label: '群组' },
  { code: 'video', label: '视频' },
  { code: 'photo', label: '图片' },
  { code: 'audio', label: '音乐' },
  { code: 'post', label: '消息' },
  { code: 'bot', label: '机器人' },
  { code: 'file', label: '文件' },
];

const KIND_LABELS = {
  channel: '频道', group: '群组', video: '视频', photo: '图片', audio: '音乐',
  post: '消息', bot: '机器人', file: '文件', article: '文章', sticker: '贴纸',
};

function freshSearch() {
  return { chip: 'all', sort: 'rel', minor: false, page: 1, data: null };
}

const state = {
  nav: 'search',        // search | discover | groups | me
  segment: 'hot',       // hot | video | group | channel | content
  hotWindow: '3d',      // today | yesterday | 3d | 7d | month
  adult: false,         // 18+ 成人热点 toggle (off = hide adult hot keywords)
  query: '',            // active search query; empty = home view
  hot: { window: null, data: null },
  search: freshSearch(),
  hotSeq: 0,
  feedSeq: 0,
  reqSeq: 0,
};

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

function hitPost(hit) {
  const d = hit.document || {};
  const m = d.media_meta || {};
  const isVideo = d.doc_kind === 'video';
  const spec = [m.height >= 1080 ? '1080P+' : '', m.has_chinese_sub ? '🈵中字' : '', fmtSize(m.file_size_bytes)]
    .filter(Boolean).join(' · ');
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
    isVideo ? h('button', { type: 'button', class: 'media-card', onclick: () => openLink(d.url) },
      h('div', { class: 'play-btn', text: '▶' }),
      h('div', { class: 'media-hint', text: '点击跳转 Telegram 原频道播放' }),
      h('div', { class: 'media-badges' },
        h('span', { class: 'mbadge', text: `⏱ ${fmtDur(m.duration_secs) || '正片'}` }),
        h('span', { class: 'mbadge', text: spec || '视频' }))) : null,
    h('div', { class: 'actions' },
      likeButton(d),
      h('span', { class: 'act-btn', text: `🔁 ${Number(d.forwards) || 0}` }),
      h('span', { text: `👁 ${Number(d.views) || 0}` })));
}

// ---------------------------------------------------------------------------
// 顶部搜索框 / 分类胶囊 / 底部导航
// ---------------------------------------------------------------------------

function updateChrome() {
  const seg = document.getElementById('home-segments');
  seg.classList.toggle('hidden', !(state.nav === 'search' && !state.query));
  for (const b of document.querySelectorAll('#home-segments .seg')) {
    const on = b.dataset.seg === state.segment;
    b.classList.toggle('active', on);
    b.setAttribute('aria-selected', String(on));
  }
  for (const b of document.querySelectorAll('#bottom-nav .nav-item')) {
    b.classList.toggle('active', b.dataset.nav === state.nav);
  }
}

function renderHome() {
  updateChrome();
  if (state.nav !== 'search') return;
  if (state.query) { fetchSearch(); return; }
  if (state.segment === 'hot') { loadHot(false); return; }
  loadSegment(state.segment);
}

// ---------------------------------------------------------------------------
// 搜索首页：🔥 正在发生 (近 7 天? no: 5 个时间窗：今天/昨天/近三天/近七天/当月)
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

function renderHot() {
  const view = document.getElementById('view');
  const data = (state.hot.data && state.hot.data.window === state.hotWindow) ? state.hot.data : null;
  if (!data) { loadHot(true); return; }

  const windows = (Array.isArray(data.windows) && data.windows.length) ? data.windows : DEFAULT_WINDOWS;
  const all = Array.isArray(data.keywords) ? data.keywords : [];
  const visible = state.adult ? all : all.filter((k) => !k.adult);
  const total = visible.length;

  const adultBtn = h('button', {
    type: 'button',
    class: `adult-pill${state.adult ? ' on' : ''}`,
    'aria-pressed': String(state.adult),
    onclick: () => { state.adult = !state.adult; renderHot(); },
  },
    h('span', { class: 'adult-ic', text: '18+' }),
    h('span', { text: state.adult ? '成人热点 ✓' : '成人热点' }));

  const winRow = h('div', { class: 'window-row', role: 'tablist', 'aria-label': '热搜时间窗' });
  for (const w of windows) {
    const on = w.code === state.hotWindow;
    winRow.append(h('button', {
      type: 'button',
      class: `win-btn${on ? ' active' : ''}`,
      'aria-selected': String(on),
      onclick: () => {
        if (state.hotWindow === w.code) return;
        state.hotWindow = w.code;
        loadHot(true);
      },
    },
      h('span', { text: w.label }),
      on ? h('span', { class: 'win-check', text: '✓' }) : null));
  }

  const list = h('div', { class: 'hot-list' });
  if (!visible.length) {
    list.append(h('div', {
      class: 'empty',
      text: state.adult ? '该时间窗还没有搜索热点。' : '该时间窗还没有可展示的热点（成人热点已折叠）。',
    }));
  } else {
    visible.forEach((item, idx) => {
      const badges = [];
      if (item.trend === 'up') badges.push(h('span', { class: 'trend up', text: '升' }));
      else if (item.trend === 'new') badges.push(h('span', { class: 'trend new', text: '新' }));
      else if (item.trend === 'hot') badges.push(h('span', { class: 'trend hot', text: '热' }));
      const rank = idx + 1; // display ranks without gaps after adult filtering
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

  view.replaceChildren(h('section', { class: 'card' },
    h('div', { class: 'card-head' },
      h('div', {},
        h('div', { class: 'card-title', text: '🔥 正在发生' }),
        h('div', { class: 'card-sub', text: `共 ${total} 条热点` })),
      adultBtn),
    winRow,
    list));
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
  };
  if (s.chip === 'channel') payload.branch = 'channel';
  else if (s.chip === 'group') payload.branch = 'group';
  else if (s.chip && s.chip !== 'all') payload.facets = { kind: s.chip };
  return payload;
}

async function fetchSearch() {
  const view = document.getElementById('view');
  const seq = ++state.reqSeq;
  try {
    const data = await api('/api/search/explain', { method: 'POST', body: JSON.stringify(buildSearchPayload()) });
    if (seq !== state.reqSeq) return;
    state.search.data = data;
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
  state.reqSeq++;
  document.getElementById('view').replaceChildren(loadingNode('搜索中…'));
  fetchSearch();
}

function renderSearchResults(data) {
  const view = document.getElementById('view');
  const s = state.search;
  const nodes = [];

  nodes.push(h('div', { class: 'results-bar' },
    h('button', { type: 'button', class: 'back-btn', text: '‹ 返回', onclick: () => goHome() }),
    h('div', { class: 'results-q', text: `“${state.query}”` }),
    h('div', { class: 'results-count', text: `共 ${Number(data.total_candidates) || 0} 条` })));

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
        rerunSearch((x) => { x.chip = c.code; });
      },
    }));
  }
  nodes.push(chips);

  const sortBox = h('div', { class: 'sort-toggle' },
    h('button', {
      type: 'button',
      class: `sort-btn${s.sort === 'rel' ? ' active' : ''}`,
      text: '♻️ 综合',
      onclick: () => { if (s.sort !== 'rel') rerunSearch((x) => { x.sort = 'rel'; }); },
    }),
    h('button', {
      type: 'button',
      class: `sort-btn${s.sort === 'new' ? ' active' : ''}`,
      text: '🆕 最新',
      onclick: () => { if (s.sort !== 'new') rerunSearch((x) => { x.sort = 'new'; }); },
    }));

  const minor = h('button', {
    type: 'button',
    class: `minor-btn${s.minor ? ' active' : ''}`,
    'aria-pressed': String(!!s.minor),
    text: s.minor ? '✅ 已过滤未成年' : '🔞 过滤未成年',
    onclick: () => rerunSearch((x) => { x.minor = !x.minor; }),
  });
  nodes.push(h('div', { class: 'controls' }, sortBox, minor));

  if (data.top_ad) nodes.push(promotedPost(data.top_ad));

  const hits = data.hits || [];
  if (!hits.length) {
    nodes.push(h('div', { class: 'empty', text: '没有找到相关结果，换个关键词或分类试试' }));
  } else {
    nodes.push(...hits.map(hitPost));
  }

  const page = Number(data.page) || 1;
  const total = Number(data.total_candidates) || 0;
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
          state.reqSeq++;
          document.getElementById('view').replaceChildren(loadingNode('搜索中…'));
          fetchSearch().then(() => window.scrollTo({ top: 0 }));
        },
      }),
      h('span', { class: 'pager-info', text: `第 ${page} 页 · 共 ${total} 条` }),
      h('button', {
        type: 'button',
        class: 'pager-btn',
        disabled: !hasNext,
        text: '下一页 ›',
        onclick: () => {
          if (!hasNext) return;
          s.page += 1;
          s.data = null;
          state.reqSeq++;
          document.getElementById('view').replaceChildren(loadingNode('搜索中…'));
          fetchSearch().then(() => window.scrollTo({ top: 0 }));
        },
      })));
  }

  view.replaceChildren(...nodes);
}

// ---------------------------------------------------------------------------
// 发现：榜单快照 + 分类
// ---------------------------------------------------------------------------

async function loadDiscover() {
  const view = document.getElementById('view');
  view.replaceChildren(loadingNode('加载发现…'));
  let rankings = [];
  let dims = {};
  try {
    const [r1, r2] = await Promise.all([
      api('/api/rankings').catch(() => ({ rankings: [] })),
      api('/api/dimensions').catch(() => ({ categories: [], facets: [], quick_filters: [] })),
    ]);
    rankings = (r1 && r1.rankings) || [];
    dims = r2 || {};
  } catch {
    view.replaceChildren(errorNode('发现加载失败'));
    return;
  }
  if (state.nav !== 'discover') return;

  const nodes = [];
  for (const r of rankings) {
    const def = (r && r.def) || {};
    const items = (r && r.snapshot && Array.isArray(r.snapshot.items)) ? r.snapshot.items : [];
    if (!def.title && !items.length) continue;
    const list = h('div', { class: 'hot-list' });
    if (!items.length) {
      list.append(h('div', { class: 'empty', text: '暂无榜单快照' }));
    } else {
      for (const it of items.slice(0, 10)) {
        const title = String(it.title || it.username || '');
        const subParts = [];
        if (it.username) subParts.push(`@${it.username}`);
        if (it.member_count) subParts.push(`${Number(it.member_count)} 人`);
        if (it.avg_views) subParts.push(`均阅 ${Math.round(Number(it.avg_views))}`);
        list.append(h('button', {
          type: 'button',
          class: 'rank-item',
          onclick: () => runSearch(title || String(it.username || '')),
        },
          h('span', { class: 'rank-badge top', text: String(it.rank || '') }),
          h('span', { class: 'rank-meta' },
            h('div', { class: 'rank-title', text: title || '未知' }),
            h('div', { class: 'rank-sub', text: subParts.join(' · ') })),
          h('span', { class: 'chev', text: '›' })));
      }
    }
    nodes.push(h('section', { class: 'card' },
      h('div', { class: 'card-head' }, h('div', {},
        h('div', { class: 'card-title', text: `🏆 ${def.title || '榜单'}` }),
        h('div', { class: 'card-sub', text: String(def.metric || '') }))),
      list));
  }

  const cats = Array.isArray(dims.categories) ? dims.categories.filter((c) => c && c.enabled !== false) : [];
  const catCard = h('section', { class: 'card' },
    h('div', { class: 'card-head' }, h('div', {},
      h('div', { class: 'card-title', text: '🧭 发现分类' }),
      h('div', { class: 'card-sub', text: '点击分类直接搜索' }))));
  if (!cats.length) {
    catCard.append(h('div', { class: 'empty', text: '后台还没有配置分类' }));
  } else {
    const wrap = h('div', { class: 'cat-wrap' });
    for (const c of cats.slice(0, 40)) {
      const name = String(c.name || c.slug || '');
      wrap.append(h('button', { type: 'button', class: 'cat-chip', text: name, onclick: () => runSearch(name) }));
    }
    catCard.append(wrap);
  }
  nodes.push(catCard);
  view.replaceChildren(...nodes);
}

// ---------------------------------------------------------------------------
// 群管：拉群/拉频道入口 + 群管能力说明
// ---------------------------------------------------------------------------

async function loadGroups() {
  const view = document.getElementById('view');
  view.replaceChildren(loadingNode('加载群管…'));
  let bot = '';
  try {
    const menu = await api('/api/menu');
    if (menu && menu.bot_username) bot = String(menu.bot_username).replace(/^@/, '');
  } catch (_) { /* optional */ }
  if (state.nav !== 'groups') return;

  const actions = h('div', { class: 'group-actions' });
  if (bot) {
    actions.append(
      h('button', {
        type: 'button', class: 'group-btn primary', text: '➕ 添加到群组',
        onclick: () => openLink(`https://t.me/${bot}?startgroup=add`),
      }),
      h('button', {
        type: 'button', class: 'group-btn', text: '➕ 添加到频道',
        onclick: () => openLink(`https://t.me/${bot}?startchannel=add`),
      }));
  } else {
    actions.append(h('div', { class: 'empty', text: '请在 Telegram 客户端打开以使用一键拉群入口。' }));
  }

  const mods = [
    ['🔎', '群内搜索', '成员发送「搜 关键词」即可搜索，结果限时自动清理，不刷屏。'],
    ['👋', '入群欢迎语', '支持文本、按钮与媒体，进群自动欢迎新成员。'],
    ['🛡', '入群验证码', '拦截广告号与批量机器人，可选按钮验证。'],
    ['🚫', '屏蔽词', '命中屏蔽词自动撤回 / 删除，维护群内秩序。'],
    ['📣', '定时广告', '按计划在群内轮播公告与推广位。'],
    ['💰', '搜索分成', '群主按成员搜索 UV 获得收益，可在「我的」1:1 兑换推广金。'],
    ['⚙️', '管理指令', '群主 / 管理员发送 /group_settings 配置群搜索与群管模块。'],
  ];
  const list = h('div', { class: 'module-list' });
  for (const [ic, name, desc] of mods) {
    list.append(h('div', { class: 'module-row' },
      h('span', { class: 'module-ic', text: ic }),
      h('div', {},
        h('div', { class: 'module-name', text: name }),
        h('div', { class: 'module-desc', text: desc }))));
  }

  view.replaceChildren(
    h('section', { class: 'card' },
      h('div', { class: 'card-head' }, h('div', {},
        h('div', { class: 'card-title', text: '👥 群管与频道管理' }),
        h('div', { class: 'card-sub', text: '把机器人拉进群组 / 频道即可启用运营与群管能力' }))),
      actions),
    h('section', { class: 'card' },
      h('div', { class: 'card-head' }, h('div', {},
        h('div', { class: 'card-title', text: '🧩 群管模块' }),
        h('div', { class: 'card-sub', text: '按需在后台或群内指令开启' }))),
      list));
}

// ---------------------------------------------------------------------------
// 我的：钱包 / 充值
// ---------------------------------------------------------------------------

const PAY_STATUS = { created: '已创建', pending: '待支付', paid: '已支付', expired: '已过期', failed: '失败' };

async function loadWallet() {
  const box = document.getElementById('view');
  if (!initData) {
    box.replaceChildren(h('div', { class: 'empty', text: '请在 Telegram 内打开后使用钱包。' }));
    return;
  }
  box.replaceChildren(loadingNode('加载钱包…'));
  try {
    const r = await api('/api/payments/webapp/wallet');
    if (state.nav !== 'me') return;
    renderWallet(r);
  } catch {
    if (state.nav !== 'me') return;
    box.replaceChildren(errorNode('钱包加载失败，请稍后重试'));
  }
}

function renderWallet(r) {
  const w = r.wallet || {};
  const p = r.provider;
  const orders = r.orders || [];
  const nodes = [];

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

  nodes.push(h('button', { type: 'button', class: 'wallet-refresh', text: '刷新', onclick: loadWallet }));
  document.getElementById('view').replaceChildren(...nodes);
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
    window.setTimeout(() => { if (state.nav === 'me') loadWallet(); }, 1500);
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

document.getElementById('q-box').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') {
    e.preventDefault();
    document.getElementById('search-btn').click();
  }
});

for (const seg of document.querySelectorAll('#home-segments .seg')) {
  seg.addEventListener('click', () => {
    const next = seg.dataset.seg;
    if (!SEGMENTS.includes(next) || state.segment === next) return;
    state.segment = next;
    updateChrome();
    if (state.segment === 'hot') loadHot(false);
    else loadSegment(state.segment);
  });
}

for (const item of document.querySelectorAll('#bottom-nav .nav-item')) {
  item.addEventListener('click', () => {
    const next = item.dataset.nav;
    if (!next) return;
    state.nav = next;
    state.query = '';
    state.search = freshSearch();
    state.hotSeq++;
    state.feedSeq++;
    state.reqSeq++;
    const input = document.getElementById('q-box');
    if (input) input.value = '';
    window.scrollTo({ top: 0 });
    if (next === 'search') renderHome();
    else if (next === 'discover') { updateChrome(); loadDiscover(); }
    else if (next === 'groups') { updateChrome(); loadGroups(); }
    else { updateChrome(); loadWallet(); }
  });
}

updateChrome();
renderHome();
