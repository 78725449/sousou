// ????????????????????
import { renderContent } from './collection.js';
import { afterMutation, api, button, dataTable, errorMessage, formDialog, h, hashFor, infoDot, kv, LABELS, panel, ruleTabs, run, s, segmented, toast } from '../core.js';

export function weightInput(name, label, value, help) {
  return h('label', { class: 'field' },
    h('span', { text: label }),
    h('input', { type: 'number', name, min: '0', step: '0.01', value: value == null ? '' : String(value) }),
    help ? h('small', { class: 'help', text: help }) : null);
}

export function weightPanel(title, key, keys, section, hint) {
  return panel(title, h('div', { class: 'stack' },
    keys.map(([field, label, fallback]) => weightInput(
      `${key}.${field}`, label, section[field] ?? fallback,
      ['freshness_half_life_hours', 'window_days'].includes(field) ? '' : '同一榜内各项之和应为 1.00',
    )),
  ), { hint });
}


export function inlineRuleInput(label, name, value, step = '0.01') {
  return h('label', { class: 'rule-param' },
    h('span', { text: label }),
    h('input', { type: 'number', name, min: '0', step, value: value == null ? '' : String(value) }));
}

export async function renderAdmissionRules() {
  const data = await api('/api/admin/algorithm-weights');
  const w = data.weights || {};
  const channel = w.channel || {};
  const group = w.group || {};
  const video = w.video || {};
  const newcomer = w.newcomer || {};
  const thresholds = w.thresholds || {};
  const form = h('form', {
    class: 'stack',
    onsubmit: async (e) => {
      e.preventDefault();
      const n = (name) => Number(form.elements.namedItem(name)?.value || 0);
      const body = { weights: {
        version: 1,
        channel: { quality: n('channel.quality'), freshness: n('channel.freshness'), tgcred_share: n('channel.tgcred_share'), freshness_half_life_hours: n('channel.freshness_half_life_hours') },
        group: { online: n('group.online'), activity: n('group.activity'), freshness: n('group.freshness'), freshness_half_life_hours: n('group.freshness_half_life_hours') },
        video: { quality: n('video.quality'), engagement: n('video.engagement') },
        newcomer: { recency: n('newcomer.recency'), quality: n('newcomer.quality'), tgcred_share: n('newcomer.tgcred_share'), window_days: n('newcomer.window_days') },
        thresholds: {
          group_min_members: Math.round(n('thresholds.group_min_members')),
          channel_min_members: Math.round(n('thresholds.channel_min_members')),
          newcomer_min_members: Math.round(n('thresholds.newcomer_min_members')),
        },
      } };
      try {
        await api('/api/admin/algorithm-weights', { method: 'POST', body });
        toast('收录规则已保存');
        await afterMutation();
      } catch (err) { toast(`保存失败：${errorMessage(err)}`); }
    },
  });
  const rows = [
    { key: 'channel', title: '频道榜', hint: 'score = 质量 × 质量权重 + 更新 × 更新权重', fields: [
      ['quality', '质量分权重', 0.6, channel.quality, '0.01'],
      ['freshness', '更新权重', 0.4, channel.freshness, '0.01'],
      ['tgcred_share', '质量分内 TGCred 占比', 0.2, channel.tgcred_share, '0.01'],
      ['freshness_half_life_hours', '更新半衰期（小时）', 72, channel.freshness_half_life_hours, '1'],
    ] },
    { key: 'group', title: '群组榜', hint: '在线 + 活跃用户 + 最近活跃', fields: [
      ['online', '在线权重', 0.5, group.online, '0.01'],
      ['activity', '活跃权重', 0.35, group.activity, '0.01'],
      ['freshness', '新鲜度权重', 0.15, group.freshness, '0.01'],
      ['freshness_half_life_hours', '活跃半衰期（小时）', 168, group.freshness_half_life_hours, '1'],
    ] },
    { key: 'video', title: '视频榜', hint: '视频质量 + 浏览/转发/点击互动', fields: [
      ['quality', '内容质量权重', 0.6, video.quality, '0.01'],
      ['engagement', '互动权重', 0.4, video.engagement, '0.01'],
    ] },
    { key: 'newcomer', title: '新秀榜', hint: '收录时间窗 + 内容评级', fields: [
      ['recency', '收录时间权重', 0.4, newcomer.recency, '0.01'],
      ['quality', '评级权重', 0.6, newcomer.quality, '0.01'],
      ['tgcred_share', '评级内 TGCred 占比', 0.3, newcomer.tgcred_share, '0.01'],
      ['window_days', '新秀窗口（天）', 30, newcomer.window_days, '1'],
    ] },
    { key: 'thresholds', title: '准入门槛', hint: '审核通过时按这些门槛决定进入哪些榜；未达门槛的申请仍保留在收录列表。', fields: [
      ['group_min_members', '群组最低成员数', 50, thresholds.group_min_members, '1'],
      ['channel_min_members', '频道最低成员数', 100, thresholds.channel_min_members, '1'],
      ['newcomer_min_members', '新秀最低成员数', 50, thresholds.newcomer_min_members, '1'],
    ] },
  ];
  const table = dataTable({
    caption: '收录规则', rows, selectable: false, empty: '暂无收录规则。',
    columns: [
      { label: '规则', class: 'tight', render: (row) => h('div', { class: 'row' }, h('b', { text: row.title }), infoDot(row.hint)) },
      { label: '参数', render: (row) => h('div', { class: 'rule-params' }, row.fields.map(([field, label, fallback, value, step]) => inlineRuleInput(label, row.key === 'thresholds' ? `thresholds.${field}` : `${row.key}.${field}`, value ?? fallback, step))) },
    ],
  });
  form.append(table);
  const toolbar = h('div', { class: 'toolbar list-toolbar' },
    ruleTabs('admission'), h('span', { class: 'grow' }),
    h('button', { type: 'button', class: 'btn btn-sm btn-primary', text: '保存', onclick: () => form.requestSubmit() }));
  return { actions: [], body: h('div', { class: 'stack' }, toolbar, form) };
}

// ---------------------------------------------------------------------------- rule center

export async function renderRuleCenter(params) {
  const valid = ['admission', 'takedown', 'hit'];
  const tab = valid.includes(params.get('tab')) ? params.get('tab') : 'admission';
  if (tab === 'takedown') return renderTakedownRules(params);
  if (tab === 'hit') return renderHitRules(params);
  return renderAdmissionRules(params);
}

// ----------------------------------------------------------------------------
// 财务管理
// ----------------------------------------------------------------------------

export async function renderHitRules() {
  const data = await api('/api/admin/keywords');
  const categories = Array.isArray(data.categories) ? data.categories : [];

  const save = async (cat, terms) => {
    await api(`/api/admin/keywords/${cat.id}`, { method: 'PUT', body: { terms } });
    await afterMutation();
  };

  const termsCell = (cat) => {
    const locked = new Set(cat.locked || []);
    if (!cat.terms.length) return h('span', { class: 'muted', text: '暂无关键词' });
    return h('ul', { class: 'term-list', 'aria-label': `${cat.label}词条` }, cat.terms.map((term) => {
      const isLocked = locked.has(term);
      return h('li', { class: `term${isLocked ? ' locked' : ''}` },
        h('span', { text: term }),
        isLocked
          ? h('span', { class: 'lock', title: '锁定词：只能在代码里修改', 'aria-label': '锁定', text: '锁定' })
          : [
            h('button', {
              type: 'button', class: 'term-btn', 'aria-label': `修改 ${term}`, text: '改',
              onclick: async () => {
                const done = await formDialog({
                  title: `修改「${term}」`, description: cat.label,
                  fields: [{ name: 'term', label: '新的词', required: true, maxlength: 40, value: term }],
                  submitLabel: '保存',
                  onSubmit: (v) => save(cat, cat.terms.map((t) => (t === term ? v.term : t))),
                });
                if (done) toast(`已修改「${term}」`);
              },
            }),
            h('button', {
              type: 'button', class: 'term-btn', 'aria-label': `删除 ${term}`, text: '×',
              onclick: async () => {
                const done = await formDialog({
                  title: `删除「${term}」？`,
                  description: ['hard_block', 'minor_strong'].includes(cat.id)
                    ? `从「${cat.label}」里移除，立即生效：之后含有「${term}」的涉未成年内容将不再被这条规则拦截。`
                    : `从「${cat.label}」里移除。立即生效。`,
                  submitLabel: '删除', tone: 'danger',
                  onSubmit: () => save(cat, cat.terms.filter((t) => t !== term)),
                });
                if (done) toast(`已删除「${term}」`);
              },
            }),
          ]);
    }));
  };

  const addTerms = async (cat) => {
    const done = await formDialog({
      title: `添加关键词到「${cat.label}」`,
      description: cat.description || '',
      fields: [{ name: 'terms', label: '关键词（多个用逗号或空格分开）', required: true, maxlength: 400 }],
      submitLabel: '添加',
      onSubmit: async (v) => {
        const added = String(v.terms || '').split(/[,，\s]+/).map((t) => t.trim()).filter(Boolean);
        if (!added.length) throw new Error('请输入至少一个关键词');
        await save(cat, [...cat.terms, ...added]);
      },
    });
    if (done) toast(`已添加到「${cat.label}」`);
  };

  const resetCat = async (cat) => {
    const done = await formDialog({
      title: `「${cat.label}」恢复默认？`,
      description: '会用内置的默认词表替换当前列表，你添加的词会被移除。',
      submitLabel: '恢复默认', tone: 'danger',
      onSubmit: () => api(`/api/admin/keywords/${cat.id}/reset`, { method: 'POST' }),
    });
    if (done) { toast(`「${cat.label}」已恢复默认`); await afterMutation(); }
  };

  const table = dataTable({
    caption: '命中规则',
    rows: categories,
    selectable: false,
    empty: '暂无命中规则。',
    columns: [
      {
        label: '规则',
        render: (cat) => h('div', { class: 'row' },
          h('b', { text: cat.label }),
          h('span', { class: 'chip', text: String(cat.terms.length) }),
          infoDot(cat.description || cat.label)),
      },
      { label: '关键词', render: termsCell },
      {
        label: '操作', class: 'tight',
        render: (cat) => h('div', { class: 'row actions-nowrap' },
          button('添加', () => addTerms(cat), 'btn btn-sm btn-primary'),
          button('恢复默认', () => resetCat(cat), 'btn btn-sm btn-quiet')),
      },
    ],
  });
  table.classList.add('rule-hit-table-wrap');

  const testInput = h('input', {
    type: 'search', placeholder: '输入文本，测试会命中哪些规则', 'aria-label': '测试文本',
  });
  const testOut = h('div');
  const verdictText = { accept: '通过', reject: '拒绝', review: '转人工审核' };
  const testBar = h('form', {
    class: 'toolbar list-toolbar',
    onsubmit: async (e) => {
      e.preventDefault();
      const text = testInput.value.trim();
      if (!text) return;
      await run(e.submitter, async () => {
        const r = await api('/api/admin/keywords/test', { method: 'POST', body: { text } });
        const v = r.channel_verdict;
        testOut.replaceChildren(panel('测试结果', kv([
          ['作为内容 / 频道', r.content.blocked ? h('span', { class: 'badge bad', text: `拦截：${r.content.reason}` }) : h('span', { class: 'badge good', text: '不拦截' })],
          ['作为搜索词', r.query.blocked ? h('span', { class: 'badge bad', text: `拒绝：${r.query.reason}` }) : h('span', { class: 'badge good', text: '允许' })],
          ['年龄存疑', r.age_review ? `命中「${r.age_review[0]}」+「${r.age_review[1]}」→ 转人工` : '否'],
          ['网赌得分', `${r.gambling_score}（≥ 3 判定网赌）`],
          ['诈骗命中', `${r.fraud_hits}（≥ 2 判定诈骗）`],
          ['频道审核结论', `${verdictText[v.decision] || v.decision}${v.reason ? '：' + (LABELS.reason[v.reason] || v.reason) : ''}${v.note ? '（' + v.note + '）' : ''}`],
        ])));
      });
    },
  },
    ruleTabs('hit'),
    h('div', { class: 'searchbox grow' }, h('span', { class: 'ico', text: '🔍' }), testInput),
    h('button', { type: 'submit', class: 'btn btn-sm btn-primary', text: '测试' }),
    button('重审', async () => {
      await api('/api/admin/curation/rereview', { method: 'POST' });
      toast('已开始重新审核，完成后可在操作日志查看结果');
    }, 'btn btn-sm'));

  return { actions: [], body: h('div', { class: 'stack' }, testBar, testOut, table) };
}

export async function renderTakedownRules(params) {
  const content = await renderContent(params, { section: 'rule-center', extra: { tab: 'takedown' } });
  const body = content.body;
  const topBar = body.firstChild;
  const rest = [...body.children].slice(1);
  return {
    actions: content.actions || [],
    body: h('div', { class: 'stack' },
      topBar,
      panel('自动下架口径', kv([
        ['语言', '非中文频道下线；人工复核结论优先'],
        ['网赌', '赌博得分 ≥ 3 判定'],
        ['诈骗', '诈骗命中 ≥ 2 判定'],
        ['涉未成年', '强拦截命中直接下架或转人工'],
        ['AI 审核', '已配置时参与分流；拿不准转人工'],
        ['黑名单', '按 ID / 用户名 / 关键词 / 正则阻断收录与展示'],
      ]), { hint: '阈值属于安全策略；词表在「命中规则」Tab 维护，下架操作与黑名单管理在下方。' }),
      ...rest),
  };
}

// ---------------------------------------------------------------------------- audit
