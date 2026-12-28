import type { AccountHistory, CopyStats, LatencyPoint, PriceMove, SkipRecord, TradeHistory, TradeHistoryQuery, TradeRow } from './types';

/** Sample trade history for the demo backend (fictional accounts). */
export interface SampleHistory {
  /** Master first, then followers. */
  accounts: { login: number; follower: boolean }[];
  trades: TradeRow[];
  skips: SkipRecord[];
  /** Live copies: follower login, time, slippage and latency. */
  copies: { login: number; timeMs: number; symbol: string; slippagePips: number; latencyMs: number }[];
}

const HOUR = 3_600_000;
const SYMBOLS: { symbol: string; price: number; pip: number; pipValue: number; unit: PriceMove['unit'] }[] = [
  { symbol: 'EURUSD', price: 1.0853, pip: 0.0001, pipValue: 10, unit: 'pips' },
  { symbol: 'XAUUSD', price: 2648.1, pip: 1, pipValue: 100, unit: 'points' },
  { symbol: 'US100.cash', price: 21450, pip: 1, pipValue: 1, unit: 'points' },
];

/** Deterministic pseudo-random numbers, so screenshots stay the same. */
function rng(seed: number) {
  let s = seed;
  return () => {
    s = (s * 1_103_515_245 + 12_345) % 2_147_483_648;
    return s / 2_147_483_648;
  };
}

const round = (v: number, d = 2) => Math.round(v * 10 ** d) / 10 ** d;

/** Master trades over the last week, copied to the followers (×multiplier). */
export function sampleHistory(master: number, followers: { login: number; multiplier: number }[], now = Date.now(), seed = 7): SampleHistory {
  const rand = rng(seed);
  const trades: TradeRow[] = [];
  const copies: SampleHistory['copies'] = [];
  const skips: SkipRecord[] = [];
  const count = 22;
  for (let i = 0; i < count; i++) {
    const s = SYMBOLS[Math.floor(rand() * SYMBOLS.length)];
    const side = rand() < 0.55 ? 'Buy' : 'Sell';
    const lots = round(0.1 + rand() * 0.9, 1);
    const closedMs = now - (count - i) * 7 * HOUR + Math.floor(rand() * HOUR);
    const movePips = round(rand() * 60 - 26, 1);
    const open = s.price;
    const close = open + (side === 'Buy' ? 1 : -1) * movePips * s.pip;
    const costs = s.symbol === 'EURUSD' ? round(-0.7 * lots * 10) / 10 : 0;
    const masterId = 63_900_000 + i * 11;
    const net = round(movePips * s.pipValue * lots + costs);
    // The last follower's symbol list leaves out US100.cash.
    const copiedTo = followers.filter((_, n) => !(n === followers.length - 1 && s.symbol === 'US100.cash'));
    trades.push({ login: master, positionId: masterId, symbol: s.symbol, side, lots, openPrice: round(open, 5), closePrice: round(close, 5), closedMs, priceMove: { distance: movePips, unit: s.unit }, costs, netPnl: net, copyOf: null, copies: copiedTo.length });
    followers.forEach((f, n) => {
      if (!copiedTo.includes(f)) {
        skips.push({ id: skips.length + 1, mode: 'live', followerLogin: f.login, masterPositionId: masterId, symbol: s.symbol, reason: `${s.symbol} is not in this follower\u2019s symbol list`, timeMs: closedMs - HOUR });
        return;
      }
      const slippage = round(rand() * 1.6 - 0.3, 1);
      const latency = Math.round(110 + rand() * 180 + (rand() < 0.1 ? 400 : 0));
      const flots = round(lots * f.multiplier);
      const fmove = movePips - slippage;
      trades.push({
        login: f.login,
        positionId: 91_000_000 + i * 10 + n,
        symbol: s.symbol,
        side,
        lots: flots,
        openPrice: round(open + (side === 'Buy' ? 1 : -1) * slippage * s.pip, 5),
        closePrice: round(close, 5),
        closedMs: closedMs + 150,
        priceMove: { distance: round(fmove, 1), unit: s.unit },
        costs: round(costs * f.multiplier),
        netPnl: round(fmove * s.pipValue * flots + costs * f.multiplier),
        copyOf: masterId,
        copies: 0,
      });
      copies.push({ login: f.login, timeMs: closedMs - 2 * HOUR, symbol: s.symbol, slippagePips: slippage, latencyMs: latency });
    });
  }
  // A manual trade on the first follower: counted in its P/L, not a copy.
  trades.push({ login: followers[0].login, positionId: 92_000_001, symbol: 'EURUSD', side: 'Sell', lots: 0.5, openPrice: 1.0861, closePrice: 1.0849, closedMs: now - 30 * HOUR, priceMove: { distance: 12, unit: 'pips' }, costs: -3.5, netPnl: 56.5, copyOf: null, copies: 0 });
  skips.push({ id: skips.length + 1, mode: 'live', followerLogin: followers[followers.length - 1].login, masterPositionId: 63_999_001, symbol: 'EURUSD', reason: 'max open positions (5) reached', timeMs: now - 40 * HOUR });
  skips.push({ id: skips.length + 1, mode: 'dryRun', followerLogin: followers[0].login, masterPositionId: 63_999_002, symbol: 'EURUSD', reason: 'opened while the copier was offline; the price moved 6.4 pips from the master\u2019s entry (limit 3)', timeMs: now - 50 * HOUR });
  return { accounts: [{ login: master, follower: false }, ...followers.map((f) => ({ login: f.login, follower: true }))], trades, skips, copies };
}

/** Same rules as history.rs: nearest-rank percentile of sorted values. */
function percentile(sorted: number[], p: number): number | null {
  if (sorted.length === 0) return null;
  return sorted[Math.max(1, Math.ceil((p * sorted.length) / 100)) - 1];
}

export function copyStats(copies: SampleHistory['copies'], missed: number): CopyStats {
  const slippage = copies.map((c) => c.slippagePips);
  const latency = copies.map((c) => c.latencyMs).sort((a, b) => a - b);
  return {
    copies: copies.length,
    avgSlippagePips: slippage.length ? slippage.reduce((a, b) => a + b, 0) / slippage.length : null,
    maxSlippagePips: slippage.length ? Math.max(...slippage) : null,
    latencyMedianMs: percentile(latency, 50),
    latencyP95Ms: percentile(latency, 95),
    missed,
  };
}

export function sinceFor(period: TradeHistoryQuery['period'], now = Date.now()): number {
  if (period === 'week') return now - 7 * 24 * HOUR;
  const d = new Date(now);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

/** Same rules as trades.rs: totals per account, trades newest first. */
export function queryHistory(h: SampleHistory, q: TradeHistoryQuery, now = Date.now()): TradeHistory {
  const since = sinceFor(q.period, now);
  const scope = h.accounts.filter((a) => q.account == null || a.login === q.account);
  const inScope = (login: number) => scope.some((a) => a.login === login);
  const trades = h.trades.filter((t) => t.closedMs >= since && inScope(t.login)).sort((a, b) => b.closedMs - a.closedMs);
  const onlyFollower = q.account != null && scope.some((a) => a.follower);
  const copies = h.copies.filter((c) => c.timeMs >= since && (!onlyFollower || c.login === q.account));
  const skips = h.skips.filter((s) => s.timeMs >= since && (!onlyFollower || s.followerLogin === q.account)).sort((a, b) => b.timeMs - a.timeMs);
  const accounts: AccountHistory[] = scope.map((a) => {
    const mine = trades.filter((t) => t.login === a.login);
    return {
      login: a.login,
      trades: mine.length,
      wins: mine.filter((t) => t.netPnl > 0).length,
      losses: mine.filter((t) => t.netPnl < 0).length,
      netPnl: round(mine.reduce((sum, t) => sum + t.netPnl, 0)),
      costs: round(mine.reduce((sum, t) => sum + t.costs, 0)),
      copy: a.follower ? copyStats(copies.filter((c) => c.login === a.login), skips.filter((s) => s.followerLogin === a.login && s.mode === 'live').length) : null,
    };
  });
  const latency: LatencyPoint[] = copies.map((c) => ({ timeMs: c.timeMs, login: c.login, symbol: c.symbol, latencyMs: c.latencyMs })).sort((a, b) => a.timeMs - b.timeMs);
  return { sinceMs: since, accounts, trades: trades.slice(0, 500), skips, latency };
}

/** Two copy sets' samples as one history (skip ids kept unique). */
export function mergeHistory(a: SampleHistory, b: SampleHistory): SampleHistory {
  const offset = a.skips.length;
  return {
    accounts: [...a.accounts, ...b.accounts],
    trades: [...a.trades, ...b.trades],
    skips: [...a.skips, ...b.skips.map((s) => ({ ...s, id: s.id + offset }))],
    copies: [...a.copies, ...b.copies],
  };
}
