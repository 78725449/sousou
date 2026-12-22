// ?????????????????
import { api, button, dataTable, errorMessage, extLink, fmtCompact, fmtNum, formDialog, h, LABELS, panel, refreshButton, time, toast } from '../core.js';

export const WEIGHT_GROUPS = [
  ['相关性门槛', [
    ['min_relative_bm25', '字面匹配最低强度（相对第一名）', 0, 1, 0.01],
    ['min_vector_similarity', '语义召回最低相似度', 0, 1, 0.01],
  ]],
  ['相关性', [
    ['bm25_weight', 'BM25 字面匹配', 0, 1, 0.01],
    ['vector_weight', '语义向量', 0, 1, 0.01],
    ['media_code_exact_boost', '番号精确命中加权', 0, 1.5, 0.01],
  ]],
  ['质量与信誉', [
    ['tgcred_weight', 'TGCred 频道权威度', 0, 1, 0.01],
    ['video_quality_weight', '长片 / 高清质量', 0, 1, 0.01],
    ['engagement_weight', '互动量', 0, 1, 0.01],
    ['quality_weight', '频道质量（互动、传播、活跃、内容）', 0, 1, 0.01],
    ['adult_interest_weight', '个人成人兴趣（按用户自动学习）', 0, 1, 0.01],
    ['freshness_weight', '新鲜度', 0, 1, 0.01],
    ['bayesian_ctr_weight', '点击率（贝叶斯平滑）', 0, 1, 0.01],
    ['user_affinity_weight', '用户偏好', 0, 1, 0.01],
  ]],
  ['惩罚', [
    ['bait_clip_penalty', '引流短片惩罚', 0, 1.2, 0.01],
    ['impersonation_scam_penalty', '高仿刷量频道惩罚', 0, 1.2, 0.01],
  ]],
  ['结构参数', [
    ['freshness_half_life_hours', '新鲜度半衰期（小时）', 1, 720, 1],
    ['simhash_hamming_threshold', '近似去重阈值（SimHash 汉明距离）', 0, 16, 1],
    ['max_per_peer_per_page', '单页同一频道最多条数', 1, 10, 1],
  ]],
];

export const BREAKDOWN = [
  ['media_code_exact_boost', '番号'], ['bm25_component', 'BM25'], ['vector_component', '向量'],
  ['tgcred_component', 'TGCred'], ['video_quality_component', '质量'], ['engagement_component', '互动'], ['quality_component', '质量'], ['interest_component', '兴趣'],
  ['freshness_component', '新鲜度'], ['bayesian_ctr_component', 'CTR'], ['user_affinity_component', '偏好'],
];

export function renderExplainResult(resp) {
  const meta = h('p', { class: 'muted small' },
    `归一化：${resp.normalized_query || '—'} · 识别番号：${resp.extracted_codes.length ? resp.extracted_codes.join('、') : '无'} · 候选 ${fmtNum(resp.total_candidates)} 条 · 耗时 ${resp.latency_ms} ms`,
    resp.safe_ios_filtered_count ? ` · iOS 合规屏蔽 ${resp.safe_ios_filtered_count} 条` : '');
  const adNodes = (Array.isArray(resp.ranked_ads) ? resp.ranked_ads : []).map((ad) => h('div', { class: 'hit-card' },
    h('div', { class: 'meta' },
      h('span', { class: 'badge warn', text: `关键词排名 #${ad.order_id}` }),
      `第 ${ad.rank} 名 · ${ad.advertiser || ''}`),
    h('h3', {}, extLink(ad.target_url, ad.title))));
  if (resp.top_ad) {
    adNodes.push(h('div', { class: 'hit-card' },
      h('div', { class: 'meta' }, h('span', { class: 'badge warn', text: `置顶广告 #${resp.top_ad.campaign_id}` }), resp.top_ad.advertiser),
      h('h3', {}, extLink(resp.top_ad.target_url, resp.top_ad.title))));
  }
  if (!resp.hits.length) return h('div', { class: 'stack' }, meta, ...adNodes, h('p', { class: 'empty', text: '没有结果。' }));

  return h('div', { class: 'stack' }, meta, ...adNodes, h('ol', { class: 'hits' }, resp.hits.map((hit, i) => {
    const d = hit.document;
    const b = hit.breakdown || {};
    const body = d.body.length > 220 ? `${d.body.slice(0, 220)}…` : d.body;
    return h('li', { class: 'hit-card' },
      h('header', {},
        h('h3', {}, `${i + 1}. `, extLink(d.url, d.title || '(无标题)')),
        h('span', { class: 'score', text: hit.score.toFixed(3) })),
      h('div', { class: 'meta' },
        h('span', { class: 'badge', text: LABELS.docKind[d.doc_kind] || d.doc_kind }),
        h('span', { class: 'wrap-anywhere', text: `${d.peer_title} · TGCred ${hit.peer_tgcred.toFixed(2)} · ${fmtCompact(hit.peer_member_count)} 成员` }),
        hit.impersonation_warning ? h('span', { class: 'badge bad', text: '疑似高仿刷量' }) : null,
        hit.is_short_preview_clip ? h('span', { class: 'badge warn', text: '引流短片' }) : null,
        hit.folded_similar_count ? h('span', { class: 'badge', text: `折叠同源 ${hit.folded_similar_count} 条` }) : null,
        d.is_nsfw ? h('span', { class: 'chip', text: '成人' }) : null),
      body ? h('p', { class: 'body', text: body }) : null,
      hit.breakdown ? h('div', { class: 'breakdown' },
        BREAKDOWN.filter(([k]) => b[k]).map(([k, label]) => h('span', { text: `${label} +${b[k].toFixed(3)}` })),
        b.bait_clip_penalty ? h('span', { class: 'neg', text: `引流惩罚 -${b.bait_clip_penalty.toFixed(3)}` }) : null,
        b.impersonation_penalty ? h('span', { class: 'neg', text: `高仿惩罚 -${b.impersonation_penalty.toFixed(3)}` }) : null) : null);
  })));
}

export async function renderRanking(params) {
  let saved = await api('/api/weights');
  const current = { ...saved };
  const keys = WEIGHT_GROUPS.flatMap(([, items]) => items.map(([k]) => k));
  const controls = new Map();
  const dirty = h('span', { class: 'dirty', hidden: true, text: '有未保存的修改' });
  const markDirty = () => { dirty.hidden = keys.every((k) => Number(current[k]) === Number(saved[k])); };
  const setValue = (key, val) => {
    current[key] = val;
    const c = controls.get(key);
    c.range.value = val;
    c.num.value = val;
  };

  const fieldsets = WEIGHT_GROUPS.map(([title, items]) => h('fieldset', {}, h('legend', { text: title }), items.map(([key, label, min, max, step]) => {
    const id = `w-${key}`;
    const parse = (v) => (step >= 1 ? Math.round(Number(v)) : Number(v));
    const range = h('input', { type: 'range', min, max, step, value: current[key], 'aria-labelledby': `${id}-label` });
    const num = h('input', { type: 'number', id, min, max, step, value: current[key] });
    range.addEventListener('input', () => { current[key] = parse(range.value); num.value = current[key]; markDirty(); });
    num.addEventListener('input', () => {
      if (num.value === '' || !num.checkValidity()) return;
      current[key] = parse(num.value);
      range.value = current[key];
      markDirty();
    });
    controls.set(key, { range, num });
    return h('div', { class: 'weight' }, h('label', { for: id, id: `${id}-label`, text: label }), range, num);
  })));

  const out = h('div', { class: 'stack' }, h('p', { class: 'muted', text: '输入一个查询，查看每条结果的得分构成。' }));
  const q = h('input', { type: 'search', name: 'q', required: true, value: params.get('q') || '', class: 'grow', placeholder: '番号、关键词或频道名', 'aria-label': '查询词' });
  const vf = h('select', { name: 'video_filter', 'aria-label': '视频筛选' },
    [['all', '全部'], ['long', '长片 >15 分钟'], ['hd', '1080P / 4K'], ['sub', '中文字幕'], ['pack', '合集']].map(([v, l]) => h('option', { value: v, text: l })));
  const profile = h('select', { name: 'bot_profile', 'aria-label': '机器人模式' },
    [['full_access', '无限制机器人'], ['safe_ios', 'iOS 合规机器人']].map(([v, l]) => h('option', { value: v, text: l })));
  const runExplain = async () => {
    if (!q.value.trim()) return;
    out.replaceChildren(h('p', { class: 'loading', text: '检索中…' }));
    try {
      const resp = await api('/api/search/explain', { method: 'POST', body: { query: q.value.trim(), video_filter: vf.value, bot_profile: profile.value } });
      out.replaceChildren(renderExplainResult(resp));
    } catch (err) {
      out.replaceChildren(h('p', { class: 'neg', text: errorMessage(err) }));
    }
  };
  const explainForm = h('form', { class: 'toolbar', onsubmit: (e) => { e.preventDefault(); runExplain(); } },
    q, vf, profile, h('button', { type: 'submit', class: 'btn btn-primary', text: '检索' }));

  const weightsForm = h('form', {
    class: 'weights',
    onsubmit: (e) => e.preventDefault(),
  }, fieldsets,
  h('div', { class: 'row' },
    button('保存并生效', async () => {
      const r = await api('/api/weights', { method: 'PUT', body: current });
      saved = { ...r.weights };
      markDirty();
      toast('排序权重已保存，立即生效');
      if (q.value.trim()) await runExplain();
    }, 'btn btn-primary'),
    button('撤销修改', async () => { for (const k of keys) setValue(k, saved[k]); markDirty(); }),
    dirty));

  if (q.value.trim()) runExplain();
  return {
    actions: [button('重算 TGCred 与质量分', async () => {
      const r = await api('/api/tgcred/recompute', { method: 'POST' });
      toast(`已重算 ${fmtNum(r.recomputed_peers)} 个频道的 TGCred 与质量分`);
      if (q.value.trim()) await runExplain();
    }), button('重建语义向量', async () => {
      const ok = await formDialog({
        title: '重建语义向量',
        description: '把所有频道卡片和需要向量的帖子重新向量化，写入当前的向量库。更换向量模型后需要做一次；期间搜索照常可用，只是语义匹配会逐步恢复。完成后可在操作日志查看结果。',
        submitLabel: '开始',
        onSubmit: () => api('/api/admin/vectors/rebuild', { method: 'POST' }),
      });
      if (ok) toast('已开始重建语义向量');
    })],
    body: h('div', { class: 'cols' },
      panel('排序权重', weightsForm, { hint: '保存后立即生效，并写入数据库' }),
      panel('结果透视', h('div', { class: 'stack' }, explainForm, out))),
  };
}

// ---------------------------------------------------------------------------- keywords

export async function renderAudit() {
  const entries = await api('/api/admin/audit?limit=200');
  return {
    actions: [refreshButton()],
    body: dataTable({
      caption: '操作日志',
      rows: entries,
      empty: '还没有操作记录。',
      columns: [
        { label: '时间', render: (e) => time(e.created_at) },
        { label: '操作', render: (e) => LABELS.action[e.action] || e.action },
        { label: '对象', render: (e) => h('span', { class: 'mono wrap-anywhere', text: e.target || '—' }) },
        {
          label: '详情',
          render: (e) => {
            const text = JSON.stringify(e.detail);
            if (!text || text === '{}') return h('span', { class: 'muted', text: '—' });
            return text.length <= 100
              ? h('code', { class: 'wrap-anywhere', text })
              : h('details', {}, h('summary', { class: 'small', text: `${text.slice(0, 80)}…` }),
                h('code', { class: 'wrap-anywhere', text: JSON.stringify(e.detail, null, 1) }));
          },
        },
      ],
    }),
  };
}

// ---------------------------------------------------------------------------- earning rules
