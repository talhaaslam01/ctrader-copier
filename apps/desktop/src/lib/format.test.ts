import { describe, expect, it } from 'vitest';
import type { ActivityEntry } from '../api/types';
import { averageLatency, describeEvent, formatDuration, formatMoney, formatPrice, nextFtmoReset, statusLook, titleCase, tokenExpiry } from './format';

const at = (e: object, id = 1) => ({ id, timeMs: 0, ...e }) as ActivityEntry;

describe('describeEvent', () => {
  it('labels dry-run actions as "would" and live ones as sent', () => {
    const dry = describeEvent(at({ type: 'action', mode: 'dryRun', login: 7, description: 'OPEN BUY 1.00 lots EURUSD' }));
    expect(dry).toMatchObject({ kind: 'dryRun', label: 'Dry run', account: 7, text: 'Would open BUY 1.00 lots EURUSD' });
    const live = describeEvent(at({ type: 'action', mode: 'live', login: 7, description: 'OPEN BUY 1.00 lots EURUSD' }));
    expect(live).toMatchObject({ kind: 'sent', label: 'Sent', text: 'OPEN BUY 1.00 lots EURUSD' });
  });

  it('covers every event type', () => {
    expect(describeEvent(at({ type: 'masterChange', description: 'master opened X' })).text).toBe('Master opened X');
    expect(describeEvent(at({ type: 'notice', login: 7, kind: 'skipped', message: 'm' })).label).toBe('Skipped');
    expect(describeEvent(at({ type: 'notice', login: 7, kind: 'adjusted', message: 'm' })).label).toBe('Adjusted');
    expect(describeEvent(at({ type: 'actionFailed', login: 7, description: 'OPEN', error: 'NOT_ENOUGH_MONEY' })).text).toContain('NOT_ENOUGH_MONEY');
    expect(describeEvent(at({ type: 'followerFilled', login: 7, masterPositionId: 1, positionId: 2, latencyMs: 150 })).text).toContain('150 ms');
    expect(describeEvent(at({ type: 'warning', message: 'connection lost' })).kind).toBe('warning');
    expect(describeEvent(at({ type: 'reconnecting', attempt: 2, delaySecs: 5, reason: 'server closed' })).text).toContain('Attempt 2 in 5s');
    expect(describeEvent(at({ type: 'reconnected', attempts: 3 })).label).toBe('Reconnected');
    expect(describeEvent(at({ type: 'started', mode: 'dryRun', masterLogin: 1, followers: [2, 3], masterPositions: 0, linkedPositions: 0 })).text).toContain(
      'Dry run started',
    );
  });
});

describe('helpers', () => {
  it('averages latency from fills only', () => {
    expect(averageLatency([])).toBeNull();
    expect(
      averageLatency([
        at({ type: 'followerFilled', login: 1, masterPositionId: 1, positionId: 1, latencyMs: 100 }, 1),
        at({ type: 'followerFilled', login: 1, masterPositionId: 1, positionId: 2, latencyMs: 201 }, 2),
        at({ type: 'followerFilled', login: 1, masterPositionId: 1, positionId: 3, latencyMs: null }, 3),
        at({ type: 'warning', message: 'x' }, 4),
      ]),
    ).toBe(151);
  });

  it('formats prices, durations and statuses', () => {
    expect(formatPrice(1.0853200000001)).toBe('1.08532');
    expect(formatPrice(null)).toBe('—');
    expect(formatDuration(0, 59_000)).toBe('59s');
    expect(formatDuration(0, 3_725_000)).toBe('1h 2m');
    expect(statusLook({ master: 1, state: 'running', mode: 'dryRun', error: null, startedAtMs: 0, seq: 1 }).label).toBe('Dry run');
    expect(statusLook({ master: 1, state: 'running', mode: 'live', error: null, startedAtMs: 0, seq: 1 }).label).toBe('Live');
    expect(statusLook({ master: 1, state: 'stopped', mode: null, error: null, startedAtMs: null, seq: 0 }).label).toBe('Stopped');
    expect(formatMoney(100000, 'USD')).toMatch(/^100.000\.00 USD$/);
    expect(formatMoney(null, 'USD')).toBe('—');
    expect(titleCase('SPREAD BETTING')).toBe('Spread Betting');
  });
});

describe('tokenExpiry', () => {
  const now = Date.UTC(2026, 11, 20, 12, 0, 0);
  const day = 86_400_000;

  it('is ok well before the renewal window', () => {
    const t = tokenExpiry(now + 29 * day, 7, now);
    expect(t.state).toBe('ok');
    expect(t.relative).toMatch(/29 days/);
    expect(t.date).toMatch(/2027/);
  });

  it('flags the renewal window and expired tokens', () => {
    expect(tokenExpiry(now + 5 * day, 7, now)).toMatchObject({ state: 'renewSoon' });
    expect(tokenExpiry(now + 7 * day, 7, now).state).toBe('renewSoon');
    expect(tokenExpiry(now - 2 * day, 7, now)).toMatchObject({ state: 'expired' });
    expect(tokenExpiry(now - 2 * day, 7, now).relative).toMatch(/2 days ago/);
  });

  it('uses hours and minutes when close', () => {
    expect(tokenExpiry(now + 5 * 3_600_000, 7, now).relative).toMatch(/5 hours/);
    expect(tokenExpiry(now + 10 * 60_000, 7, now).relative).toMatch(/10 minutes/);
  });
});

describe('alertFor', async () => {
  const { alertFor } = await import('./alerts');
  it('alerts only for important events', () => {
    expect(alertFor(at({ type: 'actionFailed', login: 7, description: 'OPEN', error: 'NOT_ENOUGH_MONEY' }))?.title).toBe('Copy failed');
    expect(alertFor(at({ type: 'warning', message: 'daily loss guard' }))?.body).toBe('daily loss guard');
    expect(alertFor(at({ type: 'reconnecting', attempt: 1, delaySecs: 1, reason: 'lost' }))?.title).toBe('Connection lost');
    expect(alertFor(at({ type: 'reconnecting', attempt: 2, delaySecs: 2, reason: 'lost' }))).toBeNull();
    expect(alertFor(at({ type: 'reconnected', attempts: 2 }))?.title).toBe('Reconnected');
    expect(alertFor(at({ type: 'masterChange', description: 'x' }))).toBeNull();
    expect(alertFor(at({ type: 'action', mode: 'dryRun', login: 7, description: 'OPEN' }))).toBeNull();
  });
});

describe('FTMO day reset', () => {
  it('is midnight in Prague, in winter and in summer', () => {
    // 23 Dec, noon UTC: Prague is UTC+1, so midnight there is 23:00 UTC.
    expect(nextFtmoReset(Date.UTC(2026, 11, 23, 12))).toBe(Date.UTC(2026, 11, 23, 23));
    // 10 Jul: Prague is UTC+2, so midnight there is 22:00 UTC.
    expect(nextFtmoReset(Date.UTC(2026, 6, 10, 12))).toBe(Date.UTC(2026, 6, 10, 22));
    // Just after a reset, the next one is a day later.
    expect(nextFtmoReset(Date.UTC(2026, 11, 23, 23, 0, 1))).toBe(Date.UTC(2026, 11, 24, 23));
    // The night summer time ends (25 Oct 2026), the day is 25 hours long.
    expect(nextFtmoReset(Date.UTC(2026, 9, 25, 12))).toBe(Date.UTC(2026, 9, 25, 23));
  });
});
