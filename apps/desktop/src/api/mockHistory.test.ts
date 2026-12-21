import { describe, expect, it } from 'vitest';
import { queryHistory, sampleHistory, statsFor } from './mockHistory';
import type { CopyRecord } from './types';

const copy = (over: Partial<CopyRecord>): CopyRecord => ({
  id: 1,
  mode: 'live',
  followerLogin: 5100002,
  followerPositionId: 1,
  masterPositionId: 1,
  symbol: 'EURUSD',
  side: 'Buy',
  lots: 1,
  masterPrice: 1.1,
  fillPrice: 1.1,
  slippagePips: null,
  latencyMs: null,
  openedMs: 0,
  closedLots: 1,
  closePrice: 1.1,
  pnl: null,
  closedMs: 1,
  note: null,
  ...over,
});

describe('trade history (mock)', () => {
  it('computes the same stats as history.rs', () => {
    const s = statsFor(5100002, [
      copy({ pnl: 20, slippagePips: 0.5, latencyMs: 100 }),
      copy({ pnl: -5, slippagePips: 1.5, latencyMs: 300 }),
      copy({ closedMs: null, closedLots: 0, latencyMs: 200 }),
    ], 2);
    expect(s).toMatchObject({ copies: 3, open: 1, closed: 2, netPnl: 15, wins: 1, losses: 1, avgSlippagePips: 1, maxSlippagePips: 1.5, latencyMedianMs: 200, latencyP95Ms: 300, missed: 2 });
  });

  it('filters by mode, follower and period', () => {
    const now = Date.now();
    const h = sampleHistory([5100002, 5100003], now);
    const live = queryHistory(h, { mode: 'live', follower: null, sinceMs: null });
    expect(live.copies.every((c) => c.mode === 'live')).toBe(true);
    expect(live.copies[0].openedMs).toBeGreaterThanOrEqual(live.copies[1].openedMs);
    expect(live.followers.map((f) => f.followerLogin)).toEqual([5100002, 5100003]);
    const one = queryHistory(h, { mode: 'live', follower: 5100003, sinceMs: null });
    expect(one.copies.every((c) => c.followerLogin === 5100003)).toBe(true);
    const recent = queryHistory(h, { mode: 'live', follower: null, sinceMs: now - 86_400_000 });
    expect(recent.copies.length).toBeLessThan(live.copies.length);
    const dry = queryHistory(h, { mode: 'dryRun', follower: null, sinceMs: null });
    expect(dry.total.netPnl).toBeNull();
    expect(dry.copies.every((c) => c.slippagePips == null && c.latencyMs == null)).toBe(true);
  });
});
