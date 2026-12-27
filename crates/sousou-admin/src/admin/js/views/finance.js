// ????????????????????????
import { $, afterMutation, api, badge, button, dataTable, errorMessage, fieldEl, filterTabs, fmtNum, formActions, formCard, formDialog, h, hashFor, kv, LABELS, money, panel, refreshButton, signedMoney, tile, time, toast, toCents, uid, uidLink } from '../core.js';
import { renderCurrentRoute } from '../navigation.js';

export async function renderWithdrawals(params) {
  const status = params.get('status') || 'pending';
  // 待打款页的「共 N 笔，合计 X」读 overview.finance 的服务端全量汇总（不受 limit=200 截断）；
  // 其它状态不显示该行，也就不用拉 overview。
  const [list, ov] = await Promise.all([
    api(`/api/admin/withdrawals?status=${encodeURIComponent(status)}&limit=200`),
    status === 'pending' ? api('/api/admin/overview').catch(() => null) : Promise.resolve(null),
  ]);

  const copy = (text) => button('复制', async () => {
    await navigator.clipboard.writeText(text);
    toast('已复制收款地址');
  }, 'btn btn-sm btn-quiet');

  const summaryOf = (w) => kv([
    ['金额', h('b', { text: money(w.amount_cents) })],
    ['网络', w.chain === 'TRC20' ? 'USDT-TRC20' : 'TON'],
    ['收款地址', h('code', { class: 'wrap-anywhere', text: w.address })],
    ['用户', String(w.tg_user_id)],
  ]);

  const actionsFor = (w) => (w.status !== 'pending' ? h('span', { class: 'muted', text: '—' }) : h('div', { class: 'actions' },
    button('标记已打款', async () => {
      // X-7：两阶段确认。先领一次性令牌（5 分钟有效、绑定提现 id），
      // 弹窗二次确认后带 confirm_token 调正式接口；令牌校验通过即消费，防重放。
      const done = await formDialog({
        title: `确认提现 #${w.id} 已打款`,
        description: '先在钱包里完成转账，再填写链上交易哈希。标记后无法撤回。',
        summary: summaryOf(w),
        fields: [{ name: 'hash', label: '打款交易哈希', required: true, maxlength: 200, placeholder: '链上 tx hash' }],
        submitLabel: '确认已打款',
        onSubmit: async (v) => {
          const issued = await api(`/api/admin/withdrawals/${w.id}/confirm-token`, { method: 'POST' });
          const ok = window.confirm(`确认提现 #${w.id}（${money(w.amount_cents)}）已打款？此操作不可撤回。`);
          if (!ok) throw new Error('已取消打款确认，未提交。');
          return api(`/api/admin/withdrawals/${w.id}/paid`, {
            method: 'POST',
            body: { payout_tx_hash: v.hash, confirm_token: issued.confirm_token },
          });
        },
      });
      if (done) { toast(`提现 #${w.id} 已标记为已打款`); await afterMutation(); }
    }, 'btn btn-sm btn-primary'),
    button('驳回', async () => {
      const done = await formDialog({
        title: `驳回提现 #${w.id}`,
        description: `冻结的 ${money(w.amount_cents)} 会退回该用户的群收益余额。`,
        summary: summaryOf(w),
        fields: [{ name: 'reason', label: '驳回原因', type: 'textarea', required: true, placeholder: '例如：地址网络与所选链不符' }],
        submitLabel: '驳回并退回',
        tone: 'danger',
        onSubmit: (v) => api(`/api/admin/withdrawals/${w.id}/reject`, { method: 'POST', body: { reason: v.reason } }),
      });
      if (done) { toast(`提现 #${w.id} 已驳回，${money(w.amount_cents)} 已退回`); await afterMutation(); }
    })));

  // 服务端全量汇总优先；overview 取不到时回退列表自算（只影响显示，不影响操作）。
  const pendingCount = ov ? Number(ov.finance?.pending_withdrawals || 0) : list.length;
  const total = ov ? Number(ov.finance?.pending_withdrawal_cents || 0)
    : list.filter((w) => w.status === 'pending').reduce((acc, w) => acc + w.amount_cents, 0);
  return {
    actions: [refreshButton()],
    body: h('div', { class: 'stack' },
      h('div', { class: 'row' },
        filterTabs('withdrawals', status, [['pending', '待打款'], ['paid', '已打款'], ['rejected', '已驳回'], ['all', '全部']], '按状态筛选'),
        status === 'pending' && pendingCount > 0 ? h('span', { class: 'muted', text: `共 ${fmtNum(pendingCount)} 笔，合计 ${money(total)}` }) : null),
      dataTable({
        caption: '提现申请',
        rows: list,
        empty: status === 'pending' ? '没有待处理的提现。' : '没有符合条件的提现记录。',
        columns: [
          { label: '申请', render: (w) => [h('span', { class: 'mono', text: `#${w.id}` }), h('span', { class: 'sub' }, time(w.created_at))] },
          { label: '用户', render: (w) => uidLink(w.tg_user_id) },
          { label: '金额', num: true, render: (w) => h('b', { text: money(w.amount_cents) }) },
          {
            label: '收款',
            render: (w) => [h('span', { class: 'chip', text: w.chain }), h('code', { class: 'wrap-anywhere', text: ` ${w.address} ` }), copy(w.address)],
          },
          {
            label: '状态',
            render: (w) => [badge(LABELS.withdrawal, w.status),
              w.payout_tx_hash ? h('span', { class: 'sub mono wrap-anywhere', text: w.payout_tx_hash }) : null,
              w.reject_reason ? h('span', { class: 'sub wrap-anywhere', text: w.reject_reason }) : null,
              w.processed_at ? h('span', { class: 'sub' }, '处理于 ', time(w.processed_at)) : null],
          },
          { label: '操作', render: actionsFor },
        ],
      })),
  };
}

// ---------------------------------------------------------------------------- reports

export function txColumns(withUser) {
  return [
    { label: '时间', render: (t) => time(t.created_at) },
    withUser ? { label: '用户', render: (t) => uidLink(t.tg_user_id) } : null,
    { label: '类型', render: (t) => LABELS.txKind[t.tx_kind] || t.tx_kind },
    { label: '账户', render: (t) => LABELS.balance[t.balance_kind] || t.balance_kind },
    { label: '金额', num: true, render: (t) => h('span', { class: t.amount_cents >= 0 ? 'pos' : 'neg', text: signedMoney(t.amount_cents) }) },
    { label: '备注', render: (t) => [h('span', { class: 'wrap-anywhere', text: t.memo || '—' }), h('span', { class: 'sub mono wrap-anywhere', text: t.tx_id })] },
  ].filter(Boolean);
}

export function adjustWallet(uidValue, balance, wallet) {
  const requestId = crypto.randomUUID(); // one id per dialog: a double submit applies once
  const current = balance === 'ad' ? wallet.ad_balance_cents : wallet.earning_balance_cents;
  return formDialog({
    title: `调整${LABELS.balance[balance]}`,
    description: balance === 'ad'
      ? '增加推广金相当于线下收款后手动充值，会计入累计充值。'
      : '直接调整群主收益余额。正常情况下收益来自群 UV 分成，请写清原因。',
    summary: kv([['用户', String(uidValue)], [`当前${LABELS.balance[balance]}`, h('b', { text: money(current) })]]),
    fields: [
      { name: 'direction', label: '方向', type: 'select', value: 'credit', options: [['credit', '增加'], ['debit', '扣减']] },
      { name: 'amount', label: '金额（美元）', type: 'number', required: true, min: '0.01', step: '0.01', max: '100000' },
      { name: 'memo', label: '备注', required: true, maxlength: 200, placeholder: '例如：线下 USDT 转账 tx…' },
    ],
    submitLabel: '确认调整',
    onSubmit: (v) => api(`/api/admin/wallets/${uidValue}/adjust`, {
      method: 'POST',
      body: {
        balance,
        amount_cents: (v.direction === 'debit' ? -1 : 1) * toCents(v.amount),
        memo: v.memo,
        request_id: requestId,
      },
    }),
  });
}

export async function renderWallets(params) {
  const uidParam = (params.get('uid') || '').trim();
  const lookup = h('input', { type: 'text', name: 'uid', inputmode: 'numeric', pattern: '-?\\d+', required: true, placeholder: 'Telegram 用户 ID', value: uidParam, class: 'grow', 'aria-label': '用户 ID' });
  const lookupForm = h('form', { class: 'toolbar', onsubmit: (e) => { e.preventDefault(); location.hash = hashFor('wallets', { uid: lookup.value.trim() }); } },
    lookup, h('button', { type: 'submit', class: 'btn btn-primary', text: '查询' }));

  const [top, recent, detail] = await Promise.all([
    api('/api/admin/wallets?limit=100'),
    api('/api/admin/transactions?limit=50'),
    /^-?\d+$/.test(uidParam) ? api(`/api/admin/wallets/${uidParam}`) : Promise.resolve(null),
  ]);

  let detailPanel = null;
  if (detail) {
    const w = detail.wallet;
    const adjustButton = (balance) => button(`调整${LABELS.balance[balance]}`, async () => {
      const res = await adjustWallet(uidParam, balance, w);
      if (res) { toast(`已调整用户 ${uidParam} 的${LABELS.balance[balance]}`); await afterMutation(); }
    });
    detailPanel = panel(`用户 ${uidParam}`, h('div', { class: 'stack' },
      h('div', { class: 'balances' },
        tile('推广金', money(w.ad_balance_cents)),
        tile('群收益', money(w.earning_balance_cents)),
        tile('累计充值', money(w.total_recharged_cents)),
        tile('累计收益', money(w.total_earned_cents))),
      h('h3', { class: 'group-title', text: '流水' }),
      dataTable({ caption: '用户流水', rows: detail.transactions, columns: txColumns(false), empty: '还没有流水。' }),
      detail.withdrawals.length ? [
        h('h3', { class: 'group-title', text: '提现记录' }),
        dataTable({
          caption: '用户提现记录',
          rows: detail.withdrawals,
          columns: [
            { label: '申请', render: (x) => [h('span', { class: 'mono', text: `#${x.id}` }), h('span', { class: 'sub' }, time(x.created_at))] },
            { label: '金额', num: true, render: (x) => money(x.amount_cents) },
            { label: '收款', render: (x) => h('code', { class: 'wrap-anywhere', text: `${x.chain} ${x.address}` }) },
            { label: '状态', render: (x) => badge(LABELS.withdrawal, x.status) },
          ],
        }),
      ] : null),
    { actions: [adjustButton('ad'), adjustButton('earning')] });
  }

  return {
    body: h('div', {},
      panel('查询用户', lookupForm),
      detailPanel,
      h('div', { class: 'cols section-gap' },
        panel('余额排行', dataTable({
          caption: '余额排行',
          rows: top,
          empty: '还没有钱包。',
          columns: [
            { label: '用户', render: (w) => uidLink(w.tg_user_id) },
            { label: '推广金', num: true, render: (w) => money(w.ad_balance_cents) },
            { label: '群收益', num: true, render: (w) => money(w.earning_balance_cents) },
            { label: '累计充值', num: true, render: (w) => money(w.total_recharged_cents) },
          ],
        })),
        panel('最近流水', dataTable({ caption: '最近流水', rows: recent, columns: txColumns(true), empty: '还没有流水。' })))),
  };
}

// ---------------------------------------------------------------------------- content

export async function renderEarningRules() {
  const data = await api('/api/admin/earning-rules');
  const r = data.rules || {};
  const inv = r.invite || {};
  const promo = r.promo || {};
  const follow = r.follow_channel || {};
  const uv = r.group_uv || {};
  const usd = (cents) => (Number(cents || 0) / 100).toFixed(2);
  const num = (name) => {
    const el = form.elements.namedItem(name);
    return toCents(el ? el.value : '0');
  };
  const checked = (name) => Boolean(form.elements.namedItem(name)?.checked);

  const form = h('form', {
    class: 'stack',
    onsubmit: async (e) => {
      e.preventDefault();
      const body = {
        invite: {
          enabled: checked('invite_enabled'),
          l1_cents: num('invite_l1'),
          l2_cents: num('invite_l2'),
          valid_within_days: Math.max(1, Math.round(Number(form.elements.namedItem('invite_days')?.value || 1))),
          search_enabled: checked('invite_search_enabled'),
          search_l1_per_valid_cents: num('invite_search_l1'),
          search_l2_per_valid_cents: num('invite_search_l2'),
          search_friend_daily_cap_cents: num('invite_search_friend_cap'),
          search_daily_cap_cents: num('invite_search_daily_cap'),
          search_lifetime_cap_cents: num('invite_search_lifetime_cap'),
          search_global_daily_cap_cents: num('invite_search_global_cap'),
          global_daily_cap_cents: num('invite_global_cap'),
        },
        promo: {
          enabled: checked('promo_enabled'),
          badge_enabled: checked('promo_badge_enabled'),
          bio_enabled: checked('promo_bio_enabled'),
          first_cents: num('promo_first'),
          daily_min_cents: num('promo_min'),
          daily_max_cents: num('promo_max'),
        },
        follow_channel: {
          enabled: checked('follow_enabled'),
          first_cents: num('follow_first'),
          daily_min_cents: num('follow_min'),
          daily_max_cents: num('follow_max'),
        },
        group_uv: {
          enabled: checked('uv_enabled'),
          cents_per_uv: num('uv_cents'),
          group_daily_cap_cents: num('uv_group_cap'),
          global_daily_cap_cents: num('uv_global_cap'),
        },
      };
      const nums = [
        ...Object.values(body.invite).filter((v) => typeof v === 'number'),
        ...Object.values(body.promo).filter((v) => typeof v === 'number'),
        ...Object.values(body.follow_channel).filter((v) => typeof v === 'number'),
        ...Object.values(body.group_uv).filter((v) => typeof v === 'number'),
      ];
      if (nums.some((v) => !Number.isFinite(v) || v < 0)) {
        toast('金额与上限不能为负数');
        return;
      }
      if (body.promo.daily_min_cents > body.promo.daily_max_cents || body.follow_channel.daily_min_cents > body.follow_channel.daily_max_cents) {
        toast('每日随机下限不能大于上限');
        return;
      }
      try {
        await api('/api/admin/earning-rules', { method: 'POST', body });
        toast('收益规则已保存，立即生效');
        await afterMutation();
      } catch (err) {
        toast(`保存失败：${errorMessage(err)}`);
      }
    },
  });

  form.append(
    h('div', { class: 'callout' },
      h('b', { text: '统一收益引擎。' }),
      h('span', { text: ' 所有用户收益都写入同一钱包账本；金额最小单位为 $0.01（1 分），日界为北京时间（UTC+8）。搜索类收益按自然日聚合、次日结算；违规回收使用追加的反冲流水。' })),
    formCard('邀请与好友搜索返佣', '有效用户 = 点击邀请链接绑定后 N 天内完成一次有效搜索（首页、非空关键词、有自然结果）。好友搜索返佣按日结算到受益人收益余额。', [
      fieldEl({ type: 'checkbox', name: 'invite_enabled', label: '启用邀请奖励与好友搜索返佣', value: inv.enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_l1', label: '一级邀请奖励（美元）', value: usd(inv.l1_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_l2', label: '二级邀请奖励（美元）', value: usd(inv.l2_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_days', label: '有效用户窗口（天）', value: Number(inv.valid_within_days || 7), min: 1, max: 90, step: '1' }, 'earn'),
      fieldEl({ type: 'checkbox', name: 'invite_search_enabled', label: '启用好友搜索返佣', value: inv.search_enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_l1', label: '一级：每次有效搜索返佣（美元）', value: usd(inv.search_l1_per_valid_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_l2', label: '二级：每次有效搜索返佣（美元）', value: usd(inv.search_l2_per_valid_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_friend_cap', label: '单个好友每日返佣上限（美元，0=不限）', value: usd(inv.search_friend_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_daily_cap', label: '单受益人每日上限（美元，0=不限）', value: usd(inv.search_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_lifetime_cap', label: '单受益人累计上限（美元，0=不限）', value: usd(inv.search_lifetime_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_search_global_cap', label: '全站每日搜索返佣上限（美元，0=不限）', value: usd(inv.search_global_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'invite_global_cap', label: '全站每日邀请奖励上限（美元，0=不限）', value: usd(inv.global_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
    ]),
    formCard('推广任务奖励', '昵称奖与简介奖每日各限一次；首次按首次奖励，之后在每日随机范围内发放。', [
      fieldEl({ type: 'checkbox', name: 'promo_enabled', label: '启用推广任务奖励', value: promo.enabled }, 'earn'),
      fieldEl({ type: 'checkbox', name: 'promo_badge_enabled', label: '昵称奖励', value: promo.badge_enabled }, 'earn'),
      fieldEl({ type: 'checkbox', name: 'promo_bio_enabled', label: '个人简介奖励', value: promo.bio_enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'promo_first', label: '首次奖励（美元）', value: usd(promo.first_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'promo_min', label: '后续每日随机下限（美元）', value: usd(promo.daily_min_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'promo_max', label: '后续每日随机上限（美元）', value: usd(promo.daily_max_cents), min: 0, step: '0.01' }, 'earn'),
    ]),
    formCard('关注官方频道奖励', '用户关注系统设置中的官方频道后，每日可领一次；首次与后续随机奖励分别配置。', [
      fieldEl({ type: 'checkbox', name: 'follow_enabled', label: '启用关注官方频道奖励', value: follow.enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'follow_first', label: '首次奖励（美元）', value: usd(follow.first_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'follow_min', label: '每日随机下限（美元）', value: usd(follow.daily_min_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'follow_max', label: '每日随机上限（美元）', value: usd(follow.daily_max_cents), min: 0, step: '0.01' }, 'earn'),
    ]),
    formCard('群搜索分成（UV）', '按群 + 北京时间自然日去重搜索用户计费，排除群主本人；次日结算到群主收益余额。', [
      fieldEl({ type: 'checkbox', name: 'uv_enabled', label: '启用群搜索分成', value: uv.enabled }, 'earn'),
      fieldEl({ type: 'number', name: 'uv_cents', label: '每个独立搜索用户分成（美元）', value: usd(uv.cents_per_uv), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'uv_group_cap', label: '单群每日上限（美元，0=不限）', value: usd(uv.group_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
      fieldEl({ type: 'number', name: 'uv_global_cap', label: '全站每日上限（美元，0=不限）', value: usd(uv.global_daily_cap_cents), min: 0, step: '0.01' }, 'earn'),
    ]),
    formActions(h('button', { type: 'submit', class: 'btn btn-primary', text: '保存收益规则' })));

  const settleCard = formCard('结算状态', '后台每 5 分钟自动补结已完成自然日，并补发已达标的邀请奖励；可手动立即触发（幂等，不会重复入账）。', [
    kv([
      ['结算游标（下一个待结日）', data.cursor || '尚未初始化（首次结算从当天开始）'],
      ['手动结算', button('立即结算', async () => {
        try {
          const res = await api('/api/admin/earnings/settle', { method: 'POST', body: {} });
          const sm = res.summary || {};
          toast(`结算完成：入账 ${sm.credited_cents || 0} 分（${sm.credited_cents ? (sm.credited_cents / 100).toFixed(2) : '0.00'} USDT），重复 ${sm.duplicates || 0}，达上限 ${sm.capped || 0}`);
          await afterMutation();
        } catch (err) {
          toast(`结算失败：${errorMessage(err)}`);
        }
      }, 'btn')],
    ]),
  ]);

  return { actions: [], body: h('div', { class: 'stack' }, form, settleCard) };
}

// ---------------------------------------------------------------------------- payment channels

export async function renderPaymentChannels() {
  const data = await api('/api/admin/payment-channels');
  const c = data.channel || {};
  const usd = (cents) => (Number(cents || 0) / 100).toFixed(2);
  const form = h('form', {
    class: 'stack',
    onsubmit: async (e) => {
      e.preventDefault();
      const read = (name) => form.elements.namedItem(name);
      const body = {
        enabled: Boolean(read('enabled')?.checked),
        min_cents: toCents(read('min_usd')?.value || '0'),
        max_cents: toCents(read('max_usd')?.value || '0'),
        credit_mode: read('credit_mode')?.value || 'actual',
      };
      if (!Number.isFinite(body.min_cents) || body.min_cents < 1) {
        toast('单笔充值下限必须大于 0');
        return;
      }
      if (body.max_cents < body.min_cents) {
        toast('单笔充值上限不能小于下限');
        return;
      }
      try {
        await api('/api/admin/payment-channels', { method: 'POST', body });
        toast('收款通道已保存');
        await afterMutation();
      } catch (err) {
        toast(`保存失败：${errorMessage(err)}`);
      }
    },
  });

  const runtimeNotice = c.runtime_configured
    ? h('div', { class: 'callout' },
      h('b', { text: '收款网关已加载。' }),
      h('span', { text: ' 密钥与网关地址由环境变量管理；本页控制启停、单笔额度与记账模式。' }))
    : h('div', { class: 'callout' },
      h('b', { text: '⚠️ 收款网关尚未配置。' }),
      h('span', { text: ' 需在服务端设置 PAYMENTS_ENABLED=true 与 EPUSDT_PID / EPUSDT_SECRET_KEY / EPUSDT_BASE_URL 后重启，否则无法启用收款通道。' }));

  form.append(
    runtimeNotice,
    formCard('通道开关与额度', '保存后立即生效，无需重启。', [
      fieldEl({ type: 'checkbox', name: 'enabled', label: '启用收款通道（关闭后用户无法创建充值订单）', value: c.enabled }, 'paychan'),
      fieldEl({ type: 'number', name: 'min_usd', label: '单笔充值下限（美元）', value: usd(c.min_cents), min: 0.01, step: '0.01' }, 'paychan'),
      fieldEl({ type: 'number', name: 'max_usd', label: '单笔充值上限（美元）', value: usd(c.max_cents), min: 0.01, step: '0.01' }, 'paychan'),
      fieldEl({
        type: 'select', name: 'credit_mode', label: '到账记账模式', value: c.credit_mode,
        options: [['actual', '按链上实际到账（推荐）'], ['fiat', '按订单法币金额']],
        help: '实际到账按收到的结算币数量折算；法币金额按用户下单时的美元金额入账。',
      }, 'paychan'),
    ]),
    formCard('网关信息（只读）', '以上字段来自服务端环境变量，修改后需重启；密钥不会回显。', [
      kv([
        ['服务商', `${c.display_name || c.provider || '—'}${c.provider ? `（${c.provider}）` : ''}`],
        ['运行时配置', c.runtime_configured ? '已加载' : '未加载'],
        ['结算币种 / 网络', `${(c.token || '—').toUpperCase()} · ${(c.network || '—').toUpperCase()}`],
        ['法币汇率', c.fiat_per_usd ? `1 USD ≈ ${c.fiat_per_usd} ${(c.currency || '').toUpperCase()}` : '—'],
        ['PID', c.pid_configured ? '已配置' : '未配置'],
        ['密钥', c.secret_configured ? '已配置' : '未配置'],
        ['网关地址', h('code', { class: 'wrap-anywhere', text: c.base_url || '—' })],
        ['回调地址', h('code', { class: 'wrap-anywhere', text: c.notify_url || '—' })],
        ['支付完成跳转', h('code', { class: 'wrap-anywhere', text: c.redirect_url || '—' })],
        ['旧版 Webhook', c.legacy_webhook_enabled ? '已启用' : '未启用'],
      ]),
    ]),
    formActions(h('button', { type: 'submit', class: 'btn btn-primary', text: '保存收款通道' })));

  return { actions: [], body: form };
}

// ---------------------------------------------------------------------------- payments

export async function renderPayments(params) {
  let provider = null;
  try {
    provider = await api('/api/payments/providers');
  } catch (err) {
    if (err.status !== 503) throw err;
  }
  const data = await api('/api/payments/orders?limit=500');
  const allOrders = data.orders || [];
  // 汇总走服务端全量聚合（不受 limit=500 截断）；接口老版本无 summary 时回退到前端自算。
  const sum = data.summary || null;
  const status = params.get('status') || 'all';
  const page = Math.max(1, Number(params.get('page')) || 1);
  const pageSize = 20;
  const filtered = status === 'all' ? allOrders : allOrders.filter((o) => o.status === status);
  const pages = Math.max(1, Math.ceil(filtered.length / pageSize));
  const current = Math.min(page, pages);
  const orders = filtered.slice((current - 1) * pageSize, current * pageSize);
  const paid = allOrders.filter((o) => o.status === 'paid');
  const paidCents = sum ? Number(sum.paid_cents || 0) : paid.reduce((acc, o) => acc + Number(o.paid_cents || 0), 0);
  const pending = sum ? Number(sum.pending || 0) : allOrders.filter((o) => o.status === 'pending').length;

  const create = provider ? button('建充值订单', async () => {
    const r = await formDialog({
      title: '创建充值订单',
      description: '为用户创建一笔推广金充值订单，返回 EPUSDT 收银台链接。',
      fields: [
        { name: 'uid', label: 'Telegram UID', type: 'number', required: true },
        { name: 'amount', label: '金额（USDT）', type: 'number', required: true, min: String(provider.min_cents / 100), step: '0.01' },
      ],
      submitLabel: '创建',
      onSubmit: (v) => api('/api/payments/epusdt/create', {
        method: 'POST',
        body: { tg_user_id: Number(v.uid), amount_cents: toCents(v.amount) },
      }),
    });
    if (r) {
      toast(`订单 ${r.order_id} 已创建${r.payment_url ? '，收银台：' + r.payment_url : ''}`);
      await renderCurrentRoute();
    }
  }, 'btn') : null;

  const exportCsv = button('导出 CSV', () => {
    const header = ['order_id', 'tg_user_id', 'amount_cents', 'paid_cents', 'status', 'trade_id', 'block_transaction_id', 'created_at', 'paid_at'];
    const lines = [header.join(',')];
    for (const o of filtered) {
      lines.push(header.map((key) => `"${String(o[key] ?? '').replace(/"/g, '""')}"`).join(','));
    }
    const blob = new Blob(['\uFEFF' + lines.join('\n')], { type: 'text/csv;charset=utf-8' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = `payment-orders-${new Date().toISOString().slice(0, 10)}.csv`;
    a.click();
    URL.revokeObjectURL(a.href);
  }, 'btn');

  const tabs = filterTabs('payments', status, [
    ['all', '全部'],
    ['pending', '待支付'],
    ['paid', '已支付'],
    ['expired', '已过期'],
    ['failed', '失败'],
  ], '支付状态');

  const pager = h('div', { class: 'row section-gap' },
    current > 1 ? h('a', { class: 'btn btn-sm', href: hashFor('payments', { status, page: current - 1 }), text: '上一页' }) : null,
    h('span', { class: 'muted', text: `第 ${current}/${pages} 页 · 共 ${fmtNum(filtered.length)} 条` }),
    current < pages ? h('a', { class: 'btn btn-sm', href: hashFor('payments', { status, page: current + 1 }), text: '下一页' }) : null);

  const providerPanel = panel('支付通道', provider
    ? kv([
      ['通道', `${provider.name}（${provider.provider}）`],
      ['币种 / 网络', `${provider.token.toUpperCase()} / ${provider.network}`],
      ['结算法币', provider.currency.toUpperCase()],
      ['单笔范围', `${money(provider.min_cents)} – ${money(provider.max_cents)}`],
    ])
    : h('p', { class: 'empty', text: '当前实例未启用在线支付（PAYMENTS_ENABLED=false 或 EPUSDT_* 未配置）。' }));

  return {
    actions: [create, exportCsv, refreshButton()].filter(Boolean),
    body: h('div', {},
      h('div', { class: 'tiles section-gap' },
        tile('订单数', fmtNum(sum ? Number(sum.total || 0) : allOrders.length)),
        tile('待支付', fmtNum(pending)),
        tile('已支付', fmtNum(sum ? Number(sum.paid || 0) : paid.length)),
        tile('累计入账', money(paidCents))),
      h('div', { class: 'section-gap' }, providerPanel),
      panel('充值订单', h('div', {},
        tabs,
        dataTable({
          caption: '充值订单',
          rows: orders,
          empty: status === 'all' ? '还没有充值订单。' : '这个状态下没有订单。',
          columns: [
            { label: '订单', render: (o) => [h('span', { class: 'mono', text: o.order_id }), h('span', { class: 'sub' }, time(o.created_at))] },
            { label: '用户', render: (o) => uidLink(o.tg_user_id) },
            { label: '金额', num: true, render: (o) => [h('b', { text: money(o.amount_cents) }), o.paid_cents ? h('span', { class: 'sub' }, '实收 ', money(o.paid_cents)) : null] },
            { label: '状态', render: (o) => badge(LABELS.payment, o.status) },
            { label: '链 / 交易', render: (o) => [h('span', { class: 'sub', text: `${o.token.toUpperCase()} / ${o.network}` }), o.block_transaction_id ? h('span', { class: 'mono wrap-anywhere sub', text: o.block_transaction_id }) : null] },
            { label: 'Trade ID', render: (o) => h('span', { class: 'mono wrap-anywhere small', text: o.trade_id || '—' }) },
            { label: '支付时间', render: (o) => o.paid_at ? time(o.paid_at) : h('span', { class: 'muted', text: '—' }) },
          ],
        }),
        pager)),
    ),
  };
}

// ============================================================================
// Shell, router, counts
// ============================================================================

export async function renderFinanceOverview() {
  const txs = await api('/api/admin/transactions?limit=20').catch(() => []);
  return {
    actions: [refreshButton()],
    body: h('div', { class: 'stack' },
      h('p', { class: 'muted' },
        h('span', { text: '余额与今日消耗等汇总指标见 ' }),
        h('a', { href: '#overview', text: '控制中心' }),
        h('span', { text: '；本页只保留资金入口与最近流水。' })),
      h('h2', { class: 'group-title', text: '资金入口' }),
      h('div', { class: 'row' },
        h('a', { class: 'btn', href: hashFor('withdrawals', { status: 'pending' }), text: '提现管理' }),
        h('a', { class: 'btn', href: hashFor('payments'), text: '订单详情' }),
        h('a', { class: 'btn', href: hashFor('user-list'), text: '用户列表' }),
        h('a', { class: 'btn', href: hashFor('transactions'), text: '收支明细' })),
      panel('最近流水', dataTable({
        caption: '最近流水', rows: Array.isArray(txs) ? txs : [], columns: txColumns(true), empty: '还没有流水。',
      }), { hint: '充值、广告消耗、群分成、提现冻结/退回与余额兑换都在这里汇总。' })),
  };
}

export async function renderTransactions() {
  const txs = await api('/api/admin/transactions?limit=500');
  return {
    actions: [refreshButton()],
    body: dataTable({
      caption: '全站收支明细', rows: Array.isArray(txs) ? txs : [], columns: txColumns(true), empty: '还没有流水。',
    }),
  };
}

// ----------------------------------------------------------------------------
// 任务管理：用户搜索任务队列
// ----------------------------------------------------------------------------
