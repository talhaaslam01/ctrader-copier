import { describe, expect, it } from 'vitest';
import { copyStats, queryHistory, sampleHistory } from './mockHistory';

const MASTER = 5100001;
const A = 5100002;
const B = 5100003;

describe('trade history (mock)', () => {
  const now = Date.now();
  const h = sampleHistory(MASTER, [{ login: A, multiplier: 1 }, { login: B, multiplier: 2 }], now);

  it('computes copy stats like trades.rs', () => {
    const s = copyStats(
      [
        { login: A, timeMs: 1, symbol: 'EURUSD', slippagePips: 0.5, latencyMs: 100 },
        { login: A, timeMs: 2, symbol: 'EURUSD', slippagePips: 1.5, latencyMs: 300 },
        { login: A, timeMs: 3, symbol: 'EURUSD', slippagePips: 1, latencyMs: 200 },
      ],
      2,
    );
    expect(s).toEqual({ copies: 3, avgSlippagePips: 1, maxSlippagePips: 1.5, latencyMedianMs: 200, latencyP95Ms: 300, missed: 2 });
  });

  it('totals every account from its trades, master first', () => {
    const r = queryHistory(h, { account: null, period: 'week' }, now);
    expect(r.accounts.map((a) => a.login)).toEqual([MASTER, A, B]);
    for (const a of r.accounts) {
      const mine = r.trades.filter((t) => t.login === a.login);
      expect(a.trades).toBe(mine.length);
      expect(a.netPnl).toBeCloseTo(mine.reduce((s, t) => s + t.netPnl, 0), 2);
    }
    expect(r.accounts[0].copy).toBeNull();
    expect(r.trades[0].closedMs).toBeGreaterThanOrEqual(r.trades[1].closedMs);
    // Copies link back to master trades; the master counts them.
    const copy = r.trades.find((t) => t.login === A && t.copyOf != null)!;
    expect(r.trades.find((t) => t.positionId === copy.copyOf)!.copies).toBeGreaterThan(0);
    expect(r.trades.some((t) => t.login === A && t.copyOf == null)).toBe(true);
  });

  it('filters by account and period', () => {
    const b = queryHistory(h, { account: B, period: 'week' }, now);
    expect(b.accounts.map((a) => a.login)).toEqual([B]);
    expect(b.trades.every((t) => t.login === B)).toBe(true);
    expect(b.skips.every((s) => s.followerLogin === B)).toBe(true);
    expect(b.accounts[0].copy!.missed).toBe(b.skips.filter((s) => s.mode === 'live').length);
    const today = queryHistory(h, { account: null, period: 'today' }, now);
    expect(today.trades.length).toBeLessThan(queryHistory(h, { account: null, period: 'week' }, now).trades.length);
  });
});
