import type { CopyRecord, HistoryQuery, HistoryReport, HistoryStats, Mode, SkipRecord } from './types';

/** Sample trade history for the demo backend (fictional accounts). */
export interface SampleHistory {
  copies: CopyRecord[];
  skips: SkipRecord[];
}

const HOUR = 3_600_000;
const SYMBOLS: { symbol: string; price: number; pip: number; pipValue: number }[] = [
  { symbol: 'EURUSD', price: 1.0853, pip: 0.0001, pipValue: 10 },
  { symbol: 'XAUUSD', price: 2648.1, pip: 0.1, pipValue: 10 },
  { symbol: 'US30', price: 43210, pip: 1, pipValue: 1 },
];

/** Deterministic pseudo-random numbers, so screenshots stay the same. */
function rng(seed: number) {
  let s = seed;
  return () => {
    s = (s * 1_103_515_245 + 12_345) % 2_147_483_648;
    return s / 2_147_483_648;
  };
}

export function sampleHistory(followers: number[], now = Date.now()): SampleHistory {
  const rand = rng(7);
  const copies: CopyRecord[] = [];
  const skips: SkipRecord[] = [];
  let id = 1;
  for (const mode of ['live', 'dryRun'] as Mode[]) {
    const count = mode === 'live' ? 26 : 8;
    for (let i = 0; i < count; i++) {
      const follower = followers[i % followers.length];
      const s = SYMBOLS[Math.floor(rand() * SYMBOLS.length)];
      const side = rand() < 0.55 ? 'Buy' : 'Sell';
      const lots = Math.round((0.2 + rand() * 1.3) * 10) / 10;
      const openedMs = now - (count - i) * 5.5 * HOUR - Math.floor(rand() * HOUR);
      const slippage = mode === 'live' ? Math.round((rand() * 1.6 - 0.3) * 10) / 10 : null;
      const latency = mode === 'live' ? Math.round(110 + rand() * 180 + (rand() < 0.1 ? 400 : 0)) : null;
      const fill = s.price + (side === 'Buy' ? 1 : -1) * (slippage ?? 0) * s.pip;
      const open = i >= count - 2;
      const movePips = Math.round((rand() * 60 - 24) * 10) / 10;
      const pnl = mode === 'live' && !open ? Math.round(movePips * s.pipValue * lots * 100) / 100 : null;
      copies.push({
        id: id++,
        mode,
        followerLogin: follower,
        followerPositionId: mode === 'live' ? 9_100_000 + i : -(i + 1),
        masterPositionId: 1_000 + i,
        symbol: s.symbol,
        side,
        lots,
        masterPrice: s.price,
        fillPrice: Math.round(fill * 1e5) / 1e5,
        slippagePips: slippage,
        latencyMs: latency,
        openedMs,
        closedLots: open ? 0 : lots,
        closePrice: open ? null : Math.round((fill + (side === 'Buy' ? 1 : -1) * movePips * s.pip) * 1e5) / 1e5,
        pnl,
        closedMs: open ? null : openedMs + Math.floor(rand() * 4 * HOUR) + 600_000,
        note: null,
      });
    }
  }
  const reasons = [
    'XAUUSD is not in this follower\u2019s symbol list',
    'opened while the copier was offline; the price moved 6.4 pips from the master\u2019s entry (limit 5)',
    'max open positions (5) reached',
  ];
  reasons.forEach((reason, i) => {
    skips.push({
      id: i + 1,
      mode: 'live',
      followerLogin: followers[followers.length - 1],
      masterPositionId: 1_100 + i,
      symbol: i === 0 ? 'XAUUSD' : 'EURUSD',
      reason,
      timeMs: now - (i + 1) * 17 * HOUR,
    });
  });
  return { copies, skips };
}

/** Same rules as history.rs: nearest-rank percentile of sorted values. */
function percentile(sorted: number[], p: number): number | null {
  if (sorted.length === 0) return null;
  return sorted[Math.max(1, Math.ceil((p * sorted.length) / 100)) - 1];
}

export function statsFor(followerLogin: number, copies: CopyRecord[], missed: number): HistoryStats {
  const slippage = copies.flatMap((c) => (c.slippagePips == null ? [] : [c.slippagePips]));
  const latency = copies.flatMap((c) => (c.latencyMs == null ? [] : [c.latencyMs])).sort((a, b) => a - b);
  const known = copies.filter((c) => c.pnl != null);
  const closed = copies.filter((c) => c.closedMs != null);
  return {
    followerLogin,
    copies: copies.length,
    open: copies.length - closed.length,
    closed: closed.length,
    netPnl: known.length ? Math.round(known.reduce((sum, c) => sum + c.pnl!, 0) * 100) / 100 : null,
    wins: closed.filter((c) => (c.pnl ?? 0) > 0).length,
    losses: closed.filter((c) => (c.pnl ?? 0) < 0).length,
    avgSlippagePips: slippage.length ? slippage.reduce((a, b) => a + b, 0) / slippage.length : null,
    maxSlippagePips: slippage.length ? Math.max(...slippage) : null,
    latencyMedianMs: percentile(latency, 50),
    latencyP95Ms: percentile(latency, 95),
    missed,
  };
}

export function queryHistory(h: SampleHistory, q: HistoryQuery): HistoryReport {
  const since = q.sinceMs ?? -Infinity;
  const copies = h.copies
    .filter((c) => c.mode === q.mode && c.openedMs >= since && (q.follower == null || c.followerLogin === q.follower))
    .sort((a, b) => b.openedMs - a.openedMs);
  const skips = h.skips
    .filter((s) => s.mode === q.mode && s.timeMs >= since && (q.follower == null || s.followerLogin === q.follower))
    .sort((a, b) => b.timeMs - a.timeMs);
  const logins = [...new Set([...copies.map((c) => c.followerLogin), ...skips.map((s) => s.followerLogin)])].sort((a, b) => a - b);
  return {
    copies: copies.slice(0, 500),
    skips: skips.slice(0, 500),
    followers: logins.map((l) => statsFor(l, copies.filter((c) => c.followerLogin === l), skips.filter((s) => s.followerLogin === l).length)),
    total: statsFor(0, copies, skips.length),
  };
}
