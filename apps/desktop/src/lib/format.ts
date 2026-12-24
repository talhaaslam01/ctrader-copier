import type { ActivityEntry, CopierStatus, NoticeKind, SymbolMove } from '../api/types';

/** Activity categories used for badges and filters. */
export type ActivityKind = 'start' | 'master' | 'dryRun' | 'sent' | 'filled' | 'skipped' | 'adjusted' | 'info' | 'failed' | 'warning' | 'connection';

export interface DescribedEvent {
  kind: ActivityKind;
  label: string;
  color: string;
  /** Account the line is about (follower login), if any. */
  account: number | null;
  text: string;
}

const NOTICE: Record<NoticeKind, { kind: ActivityKind; label: string; color: string }> = {
  skipped: { kind: 'skipped', label: 'Skipped', color: 'amber' },
  adjusted: { kind: 'adjusted', label: 'Adjusted', color: 'gray' },
  info: { kind: 'info', label: 'Info', color: 'gray' },
};

export function describeEvent(e: ActivityEntry): DescribedEvent {
  switch (e.type) {
    case 'started':
      return {
        kind: 'start',
        label: 'Started',
        color: 'gray',
        account: null,
        text: `${e.mode === 'live' ? 'Live copying' : 'Dry run'} started · ${e.masterPositions} open master position(s), ${e.linkedPositions} existing copies`,
      };
    case 'masterChange':
      return { kind: 'master', label: 'Master', color: 'brand', account: null, text: capitalize(e.description) };
    case 'action':
      return e.mode === 'live'
        ? { kind: 'sent', label: 'Sent', color: 'green', account: e.login, text: e.description }
        : { kind: 'dryRun', label: 'Dry run', color: 'amber', account: e.login, text: `Would ${lowerFirstWord(e.description)}` };
    case 'actionFailed':
      return { kind: 'failed', label: 'Failed', color: 'red', account: e.login, text: `${e.description} — ${e.error}` };
    case 'notice':
      return { ...NOTICE[e.kind], account: e.login, text: e.message };
    case 'followerFilled':
      return {
        kind: 'filled',
        label: 'Filled',
        color: 'green',
        account: e.login,
        text: `Position #${e.positionId} filled (copy of master #${e.masterPositionId})${e.latencyMs != null ? ` · ${e.latencyMs} ms after master` : ''}`,
      };
    case 'warning':
      return { kind: 'warning', label: 'Warning', color: 'red', account: null, text: e.message };
    case 'reconnecting':
      return {
        kind: 'connection',
        label: 'Reconnecting',
        color: 'amber',
        account: null,
        text: `Connection lost (${e.reason}). Attempt ${e.attempt} in ${e.delaySecs}s.`,
      };
    case 'reconnected':
      return { kind: 'connection', label: 'Reconnected', color: 'green', account: null, text: `Reconnected after ${e.attempts} attempt(s) and re-synced with the accounts.` };
  }
}

/** "OPEN BUY 1.00 lots …" → "open BUY 1.00 lots …" */
function lowerFirstWord(s: string): string {
  const [first, ...rest] = s.split(' ');
  return [first.toLowerCase(), ...rest].join(' ');
}

function capitalize(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1);
}

export function formatTime(ms: number): string {
  return new Date(ms).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false });
}

export function formatMoney(v: number | null | undefined, currency?: string | null): string {
  if (v == null) return '—';
  const n = v.toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  return currency ? `${n} ${currency}` : n;
}

/** "+12.3 pips", "-45.0 points" */
export function formatMove(m: SymbolMove): string {
  const n = m.distance.toLocaleString(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  return `${m.distance > 0 ? '+' : ''}${n} ${m.unit}`;
}

/** "HEDGED" → "Hedged" */
export function titleCase(s: string): string {
  return s.toLowerCase().replace(/\b\w/g, (c) => c.toUpperCase());
}

export function formatLots(v: number): string {
  return v.toFixed(2);
}

export function formatPrice(v: number | null | undefined): string {
  if (v == null) return '—';
  // Show the precision the price actually has (up to 5 decimals).
  return String(Math.round(v * 1e5) / 1e5);
}

export function formatDuration(fromMs: number, toMs = Date.now()): string {
  const s = Math.max(0, Math.floor((toMs - fromMs) / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${s % 60}s`;
  return `${s}s`;
}

export interface StatusLook {
  label: string;
  color: string;
  description: string;
}

export function statusLook(status: CopierStatus): StatusLook {
  if (status.state === 'stopped') return { label: 'Stopped', color: 'gray', description: 'Not copying.' };
  if (status.state === 'starting') return { label: 'Starting…', color: 'brand', description: 'Connecting to cTrader…' };
  if (status.state === 'stopping') return { label: 'Stopping…', color: 'gray', description: 'Finishing the current step, then disconnecting.' };
  return status.mode === 'live'
    ? { label: 'Live', color: 'green', description: 'Copying trades to the follower accounts.' }
    : { label: 'Dry run', color: 'amber', description: 'Watching the master and simulating. Nothing is sent to followers.' };
}

/** Average copy latency from `followerFilled` events, or null. */
export function averageLatency(activity: ActivityEntry[]): number | null {
  const values = activity.flatMap((e) => (e.type === 'followerFilled' && e.latencyMs != null ? [e.latencyMs] : []));
  if (values.length === 0) return null;
  return Math.round(values.reduce((a, b) => a + b, 0) / values.length);
}

export interface TokenExpiry {
  /** ok: well before renewal · renewSoon: inside the renewal window · expired */
  state: 'ok' | 'renewSoon' | 'expired';
  /** e.g. "18 Jan 2027, 14:05" */
  date: string;
  /** e.g. "in 29 days", "in 5 hours", "2 days ago" */
  relative: string;
}

/** Describes when the access token expires relative to now. */
export function tokenExpiry(expiresAtMs: number, renewWithinDays: number, now = Date.now()): TokenExpiry {
  const diff = expiresAtMs - now;
  const state = diff <= 0 ? 'expired' : diff <= renewWithinDays * 86_400_000 ? 'renewSoon' : 'ok';
  const date = new Date(expiresAtMs).toLocaleString(undefined, { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' });
  const rtf = new Intl.RelativeTimeFormat(undefined, { numeric: 'auto' });
  const abs = Math.abs(diff);
  const relative =
    abs >= 2 * 86_400_000
      ? rtf.format(Math.round(diff / 86_400_000), 'day')
      : abs >= 3_600_000
        ? rtf.format(Math.round(diff / 3_600_000), 'hour')
        : rtf.format(Math.round(diff / 60_000), 'minute');
  return { state, date, relative };
}

/** Offset of `timeZone` from UTC at `date`, in ms (wall clock minus UTC). */
function zoneOffsetMs(timeZone: string, date: Date): number {
  const parts = new Intl.DateTimeFormat('en-US', {
    timeZone,
    hourCycle: 'h23',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  }).formatToParts(date);
  const get = (t: string) => Number(parts.find((p) => p.type === t)!.value);
  const wall = Date.UTC(get('year'), get('month') - 1, get('day'), get('hour'), get('minute'), get('second'));
  return wall - Math.floor(date.getTime() / 1000) * 1000;
}

/** FTMO's day (and its daily loss limit) resets at midnight Prague time. */
export const FTMO_TIME_ZONE = 'Europe/Prague';

/** The next FTMO day reset (midnight in Prague) as a Unix time in ms. */
export function nextFtmoReset(now = Date.now()): number {
  const off = zoneOffsetMs(FTMO_TIME_ZONE, new Date(now));
  const wall = new Date(now + off);
  const midnight = Date.UTC(wall.getUTCFullYear(), wall.getUTCMonth(), wall.getUTCDate() + 1);
  // The offset at midnight itself (differs on daylight-saving days).
  return midnight - zoneOffsetMs(FTMO_TIME_ZONE, new Date(midnight - off));
}

/** "18:00" — when the FTMO day resets, in the user's own time zone. */
export function ftmoResetLocalTime(now = Date.now()): string {
  return new Date(nextFtmoReset(now)).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', hour12: false });
}
