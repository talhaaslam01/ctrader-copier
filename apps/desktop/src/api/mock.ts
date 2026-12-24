// In-browser stand-in for the Tauri backend, with made-up accounts and a
// scripted stream of master trades. Used for UI development, tests and
// screenshots. It never talks to cTrader.
import type { Backend, BackendHandlers } from './backend';
import { mergeHistory, queryHistory, sampleHistory } from './mockHistory';
import type {
  RiskStatus,
  AccountLive,
  AccountSummary,
  ActivityEntry,
  CopierSettings,
  CopierStatus,
  CredentialsInfo,
  EngineEvent,
  EngineSnapshot,
  Mode,
  OrderView,
  PositionView,
  SymbolMove,
} from './types';
import { EMPTY_SNAPSHOT, stoppedStatus } from './types';

export interface MockOptions {
  /** Play scripted trades while the copier runs (off in tests). */
  autoplay?: boolean;
  /** Milliseconds between scripted steps. */
  stepMs?: number;
  signedIn?: boolean;
  configured?: boolean;
  /** Pre-filled activity for screenshots. */
  seedActivity?: boolean;
  /** Days until the demo access token expires (negative = already expired). */
  tokenDaysLeft?: number;
  /** Whether a tray icon is shown (default true). */
  trayAvailable?: boolean;
  /** Whether the app can install the update itself (default true). */
  updateInstallable?: boolean;
}

const MASTER = 5100001;
const FOLLOWER_A = 5100002;
const FOLLOWER_B = 5100003;
/** A second copy set: its own master and follower. */
const MASTER_2 = 5100004;
const FOLLOWER_C = 5100005;

const ACCOUNTS: AccountSummary[] = [
  { login: MASTER, ctidTraderAccountId: 41000001, environment: 'demo', broker: 'FTMO Platform', accountType: 'HEDGED', balance: 10391.5, equity: 10391.5, openPositions: 0, currency: 'USD', leverage: 100, error: null },
  { login: FOLLOWER_A, ctidTraderAccountId: 41000002, environment: 'demo', broker: 'FTMO Platform', accountType: 'HEDGED', balance: 100000, equity: 98760.4, openPositions: 2, currency: 'USD', leverage: 100, error: null },
  { login: FOLLOWER_B, ctidTraderAccountId: 41000003, environment: 'demo', broker: 'FTMO Platform', accountType: 'HEDGED', balance: 200000, equity: 191400, openPositions: 3, currency: 'USD', leverage: 100, error: null },
  { login: MASTER_2, ctidTraderAccountId: 41000004, environment: 'demo', broker: 'FTMO Platform', accountType: 'HEDGED', balance: 25120.75, equity: 25120.75, openPositions: 0, currency: 'USD', leverage: 100, error: null },
  { login: FOLLOWER_C, ctidTraderAccountId: 41000005, environment: 'demo', broker: 'FTMO Platform', accountType: 'HEDGED', balance: 50480.2, equity: 50480.2, openPositions: 0, currency: 'USD', leverage: 100, error: null },
];

/** Start of the FTMO day and account size of the sample accounts. */
const BASIS: Record<number, { dayStart: number; size: number; source: RiskStatus['accountSizeSource'] }> = {
  [MASTER]: { dayStart: 10_250, size: 10_000, source: 'initialDeposit' },
  [FOLLOWER_A]: { dayStart: 100_000, size: 100_000, source: 'settings' },
  [FOLLOWER_B]: { dayStart: 200_000, size: 200_000, source: 'settings' },
  [MASTER_2]: { dayStart: 25_000, size: 25_000, source: 'initialDeposit' },
  [FOLLOWER_C]: { dayStart: 50_000, size: 50_000, source: 'initialDeposit' },
};

/** Same rules as risk.rs (5% daily, 10% max, 1% buffer). */
export function mockRisk(balance: number, equity: number, b: { dayStart: number; size: number; source: RiskStatus['accountSizeSource'] }): RiskStatus {
  const buffer = b.size / 100;
  const dailyFloor = b.dayStart - b.size * 0.05;
  const maxFloor = b.size * 0.9;
  const used = (loss: number, allowance: number) => Math.min(Math.max(loss, 0) / allowance, 9.99) * 100;
  const blocked =
    equity <= maxFloor + buffer
      ? `max loss guard: equity ${equity.toFixed(2)} is within 1% of the 10% max loss limit (floor ${maxFloor.toFixed(2)})`
      : equity <= dailyFloor + buffer
        ? `daily loss guard: equity ${equity.toFixed(2)} is within 1% of the 5% daily loss limit (floor ${dailyFloor.toFixed(2)})`
        : null;
  return {
    balance,
    equity,
    dayStartBalance: b.dayStart,
    accountSize: b.size,
    accountSizeSource: b.source,
    dailyFloor,
    maxFloor,
    dailyUsedPct: used(b.dayStart - equity, b.size * 0.05),
    maxUsedPct: used(b.size - equity, b.size * 0.1),
    blocked,
  };
}

const SETTINGS: CopierSettings = {
  sets: [
    {
      name: null,
      master: MASTER,
      followers: [
        { login: FOLLOWER_A, enabled: true, multiplier: 1, sl_tp_mode: 'relative', max_slippage_pips: 3, missed_trade_max_pips: 3, max_lots: null, account_size: 100000, daily_loss_limit_pct: 5, max_loss_limit_pct: 10, loss_guard_buffer_pct: 1, max_open_positions: null, symbols: null },
        { login: FOLLOWER_B, enabled: true, multiplier: 2, sl_tp_mode: 'absolute', max_slippage_pips: 2, missed_trade_max_pips: 5, max_lots: 1.5, account_size: 200000, daily_loss_limit_pct: 5, max_loss_limit_pct: 10, loss_guard_buffer_pct: 1, max_open_positions: 5, symbols: ['EURUSD', 'XAUUSD', 'US30'] },
      ],
    },
    {
      name: 'Swing accounts',
      master: MASTER_2,
      followers: [
        { login: FOLLOWER_C, enabled: true, multiplier: 2, sl_tp_mode: 'relative', max_slippage_pips: 3, missed_trade_max_pips: 3, max_lots: null, account_size: null, daily_loss_limit_pct: 5, max_loss_limit_pct: 10, loss_guard_buffer_pct: 1, max_open_positions: null, symbols: null },
      ],
    },
  ],
  names: { [MASTER]: 'FTMO 10k Challenge', [FOLLOWER_A]: 'Funded 100k', [MASTER_2]: 'Swing 25k', [FOLLOWER_C]: 'Swing 50k' },
};

function pos(p: Partial<PositionView> & Pick<PositionView, 'login' | 'positionId' | 'symbol' | 'side' | 'lots'>): PositionView {
  return { simulated: false, entry: null, stopLoss: null, takeProfit: null, tpLevels: [], breakEven: null, trailing: false, copiedFrom: null, ...p };
}

type Step = (mode: Mode, sim: Sim) => EngineEvent[];

interface Sim {
  master: PositionView[];
  followers: PositionView[];
  masterOrders: OrderView[];
  followerOrders: OrderView[];
  nextSimId: number;
}

function copy(sim: Sim, login: number, master: PositionView, lots: number, mode: Mode, slippage = 0): PositionView {
  const id = mode === 'dryRun' ? -sim.nextSimId++ : 880000 + sim.nextSimId++;
  const shift = slippage * (master.side === 'Buy' ? 1 : -1);
  const round = (v: number | null) => (v == null ? null : Math.round((v + shift) * 1e5) / 1e5);
  return {
    ...master,
    login,
    positionId: id,
    simulated: mode === 'dryRun',
    lots,
    entry: round(master.entry),
    stopLoss: round(master.stopLoss),
    takeProfit: round(master.takeProfit),
    tpLevels: master.tpLevels.map((l) => ({ price: round(l.price)!, lots: (l.lots * lots) / master.lots })),
    copiedFrom: master.positionId,
  };
}

const label = (id: number) => (id < 0 ? `sim#${-id}` : `#${id}`);

const SCRIPT: Step[] = [
  (mode, sim) => {
    const m = pos({ login: MASTER, positionId: 1001, symbol: 'EURUSD', side: 'Buy', lots: 1, entry: 1.08532, stopLoss: 1.0833, takeProfit: 1.0893, tpLevels: [{ price: 1.0873, lots: 0.5 }], breakEven: { triggerPips: 10, extraPips: 1 } });
    sim.master.push(m);
    const a = copy(sim, FOLLOWER_A, m, 1, mode, mode === 'live' ? 0.00012 : 0);
    const b = copy(sim, FOLLOWER_B, m, 1.5, mode, mode === 'live' ? 0.00008 : 0);
    sim.followers.push(a, b);
    const events: EngineEvent[] = [
      { type: 'masterChange', description: 'master opened BUY 1.00 lots EURUSD #1001 @ 1.08532 SL 1.0833 TP 1.0893 levels[1.0873] BE 10p+1p' },
      { type: 'action', mode, login: FOLLOWER_A, description: 'OPEN BUY 1.00 lots EURUSD (copy of master #1001), only within 3.0 pips of 1.08532, SL 20.2 pips, TP 39.8 pips, 1 TP level(s), break-even 10p+1p' },
      { type: 'notice', login: FOLLOWER_B, kind: 'adjusted', message: 'master #1001: capped at max_lots: 1.50 lots instead of 2.00' },
      { type: 'action', mode, login: FOLLOWER_B, description: 'OPEN BUY 1.50 lots EURUSD (copy of master #1001), only within 2.0 pips of 1.08532, SL 20.2 pips, TP 39.8 pips, 1 TP level(s), break-even 10p+1p' },
    ];
    if (mode === 'live') {
      events.push(
        { type: 'followerFilled', login: FOLLOWER_A, masterPositionId: 1001, positionId: a.positionId, latencyMs: 142 },
        { type: 'followerFilled', login: FOLLOWER_B, masterPositionId: 1001, positionId: b.positionId, latencyMs: 168 },
        { type: 'action', mode, login: FOLLOWER_B, description: `SET SL 1.0833 TP 1.0893 levels[1.0873] BE 10p+1p on position ${label(b.positionId)} (copy of master #1001)` },
      );
    }
    return events;
  },
  (mode, sim) => {
    const m = pos({ login: MASTER, positionId: 1002, symbol: 'XAUUSD', side: 'Sell', lots: 0.3, entry: 2648.1, stopLoss: 2656.6, takeProfit: 2631.0, trailing: true });
    sim.master.push(m);
    const a = copy(sim, FOLLOWER_A, m, 0.3, mode);
    const b = copy(sim, FOLLOWER_B, m, 0.6, mode);
    sim.followers.push(a, b);
    return [
      { type: 'masterChange', description: 'master opened SELL 0.30 lots XAUUSD #1002 @ 2648.1 SL 2656.6 TP 2631 trailing' },
      { type: 'action', mode, login: FOLLOWER_A, description: 'OPEN SELL 0.30 lots XAUUSD (copy of master #1002), only within 3.0 pips of 2648.1, SL 85.0 pips, TP 171.0 pips, trailing' },
      { type: 'action', mode, login: FOLLOWER_B, description: 'OPEN SELL 0.60 lots XAUUSD (copy of master #1002), only within 2.0 pips of 2648.1, SL 85.0 pips, TP 171.0 pips, trailing' },
    ];
  },
  (mode, sim) => {
    const m = pos({ login: MASTER, positionId: 1003, symbol: 'GBPJPY', side: 'Buy', lots: 0.4, entry: 191.245, stopLoss: 190.9, takeProfit: 192.1 });
    sim.master.push(m);
    const a = copy(sim, FOLLOWER_A, m, 0.4, mode);
    sim.followers.push(a);
    return [
      { type: 'masterChange', description: 'master opened BUY 0.40 lots GBPJPY #1003 @ 191.245 SL 190.9 TP 192.1' },
      { type: 'action', mode, login: FOLLOWER_A, description: 'OPEN BUY 0.40 lots GBPJPY (copy of master #1003), only within 3.0 pips of 191.245, SL 34.5 pips, TP 85.5 pips' },
      { type: 'notice', login: FOLLOWER_B, kind: 'skipped', message: "master #1003: GBPJPY is not in this follower's symbol list" },
    ];
  },
  (mode, sim) => {
    const order: OrderView = { login: MASTER, orderId: 7001, simulated: false, symbol: 'USDJPY', side: 'Sell', kind: 'limit', lots: 0.5, price: 158.45, stopLoss: 158.95, takeProfit: 157.2, expiresAtMs: null, positionId: 1004 };
    sim.masterOrders.push(order);
    const copyId = mode === 'dryRun' ? -sim.nextSimId++ : 990000 + sim.nextSimId++;
    sim.followerOrders.push({ ...order, login: FOLLOWER_A, orderId: copyId, simulated: mode === 'dryRun', positionId: 1004 });
    return [
      { type: 'masterChange', description: 'master placed LIMIT SELL 0.50 lots USDJPY @ 158.45 (order #7001) SL 158.95 TP 157.2' },
      { type: 'action', mode, login: FOLLOWER_A, description: 'PLACE LIMIT SELL 0.50 lots USDJPY @ 158.45 SL 158.95 TP 157.2 (relative) (copy of master #1004)' },
      { type: 'notice', login: FOLLOWER_B, kind: 'skipped', message: "master #1004: USDJPY is not in this follower's symbol list" },
    ];
  },
  (mode, sim) => {
    const m = sim.master.find((p) => p.positionId === 1001);
    if (!m) return [];
    m.stopLoss = 1.0845;
    const events: EngineEvent[] = [{ type: 'masterChange', description: 'master changed #1001 EURUSD: was SL 1.0833 TP 1.0893 → now SL 1.0845 TP 1.0893' }];
    for (const f of sim.followers.filter((f) => f.copiedFrom === 1001)) {
      f.stopLoss = f.login === FOLLOWER_A ? 1.0845 + (f.entry! - m.entry!) : 1.0845;
      f.stopLoss = Math.round(f.stopLoss * 1e5) / 1e5;
      events.push({ type: 'action', mode, login: f.login, description: `SET SL ${f.stopLoss} TP ${f.takeProfit} on position ${label(f.positionId)} (copy of master #1001)` });
    }
    return events;
  },
  (mode, sim) => {
    const m = sim.master.find((p) => p.positionId === 1001);
    if (!m) return [];
    m.lots = 0.5;
    m.tpLevels = [];
    const events: EngineEvent[] = [{ type: 'masterChange', description: 'master closed 0.50 of 1.00 lots of #1001 EURUSD (SL/TP)' }];
    for (const f of sim.followers.filter((f) => f.copiedFrom === 1001)) {
      const filled = f.lots / 2;
      f.lots -= filled;
      f.tpLevels = [];
      events.push({ type: 'notice', login: f.login, kind: 'info', message: "master #1001: master TP level hit; the follower's own TP level handles it" });
      if (mode === 'dryRun') {
        events.push({
          type: 'action',
          mode,
          login: f.login,
          description: `FILL ${filled.toFixed(2)} lots of position ${label(f.positionId)} at its own TP level 1.0873 (${f.lots.toFixed(2)} lots left; copy of master #1001)`,
        });
      }
    }
    return events;
  },
  (mode, sim) => {
    const events: EngineEvent[] = [{ type: 'masterChange', description: 'master closed #1002 XAUUSD (manual)' }];
    sim.master = sim.master.filter((p) => p.positionId !== 1002);
    for (const f of sim.followers.filter((f) => f.copiedFrom === 1002)) {
      events.push({ type: 'action', mode, login: f.login, description: `CLOSE ${f.lots.toFixed(2)} lots of position ${label(f.positionId)} (copy of master #1002)` });
    }
    sim.followers = sim.followers.filter((f) => f.copiedFrom !== 1002);
    return events;
  },
];

/** The mock backend plus what it recorded (for tests). */
export type MockBackend = Backend & {
  readonly sentNotifications: { title: string; body: string }[];
  readonly openedUrls: string[];
  /** Test hook: emits an engine event as if the copier produced it. */
  emitActivity(event: EngineEvent): void;
  /** Test hook: pushes live balances as the account monitor would. */
  emitAccountsLive(live: AccountLive[]): void;
  /** Test hook: chooses "Go live…" in the tray menu. */
  emitGoLive(master: number): void;
  /** Test hook: opens the window from the tray. */
  emitWindowShown(): void;
  /** Times the app was asked to restart. */
  readonly restarts: number[];
};

export function createMockBackend(opts: MockOptions = {}): MockBackend {
  const { autoplay = true, stepMs = 2500, seedActivity = false } = opts;
  let signedIn = opts.signedIn ?? true;
  let tokenExpiresAtMs = Date.now() + (opts.tokenDaysLeft ?? 29) * 86_400_000;
  let settings: CopierSettings | null = opts.configured === false ? null : structuredClone(SETTINGS);
  let credentials: CredentialsInfo = { source: 'file', clientId: '12345_demoClientId', redirectUri: 'http://localhost:8765/callback', hasSecret: true };
  // Per copy set (by master login), like the app.
  const statuses: Record<number, CopierStatus> = {};
  const snapshots: Record<number, EngineSnapshot> = {};
  const pausedSets = new Set<number>();
  let seq = 0;
  const statusOf = (master: number): CopierStatus => statuses[master] ?? stoppedStatus(master);
  const anyRunning = () => Object.values(statuses).some((s) => s.state !== 'stopped');
  let activity: ActivityEntry[] = [];
  let nextId = 1;
  let timer: ReturnType<typeof setInterval> | null = null;
  let sim: Sim = { master: [], followers: [], masterOrders: [], followerOrders: [], nextSimId: 1 };
  let stepIndex = 0;
  const listeners = new Set<BackendHandlers>();
  const history = mergeHistory(
    sampleHistory(MASTER, [
      { login: FOLLOWER_A, multiplier: 1 },
      { login: FOLLOWER_B, multiplier: 2 },
    ]),
    sampleHistory(MASTER_2, [{ login: FOLLOWER_C, multiplier: 2 }], Date.now(), 11),
  );
  const delay = (ms = 120) => new Promise((r) => setTimeout(r, ms));

  const push = (event: EngineEvent, timeMs = Date.now()) => {
    const entry = { ...event, id: nextId++, timeMs } as ActivityEntry;
    activity = [...activity, entry].slice(-2000);
    listeners.forEach((l) => l.activity?.(entry));
  };
  const setStatus = (s: Omit<CopierStatus, 'seq'>) => {
    const next = { ...s, seq: ++seq };
    statuses[s.master] = next;
    listeners.forEach((l) => l.status?.(next));
    return next;
  };
  const risk = (master: number): EngineSnapshot['risk'] =>
    master === MASTER_2
      ? [{ login: FOLLOWER_C, ...mockRisk(50480.2, 50480.2, BASIS[FOLLOWER_C]) }]
      : [
    { login: FOLLOWER_A, balance: 100000, equity: 98760.4, dayStartBalance: 100000, accountSize: 100000, accountSizeSource: 'initialDeposit', dailyFloor: 95000, maxFloor: 90000, dailyUsedPct: 24.8, maxUsedPct: 12.4, blocked: null },
    {
      login: FOLLOWER_B,
      balance: 200000,
      equity: 191400,
      dayStartBalance: 200000,
      accountSize: 200000,
      accountSizeSource: 'settings',
      dailyFloor: 190000,
      maxFloor: 180000,
      dailyUsedPct: 86,
      maxUsedPct: 43,
      blocked: 'daily loss guard: equity 191400.00 is within 1% of the 5% daily loss limit (floor 190000.00)',
    },
  ];
  /** Publishes a set's positions; the scripted demo trades belong to the first set. */
  const publish = (master: number) => {
    const status = statusOf(master);
    const scripted = master === MASTER;
    const snapshot: EngineSnapshot = {
      risk: status.state === 'running' ? risk(master) : [],
      paused: pausedSets.has(master),
      mode: status.mode ?? 'dryRun',
      master: scripted ? structuredClone(sim.master) : [],
      followers: scripted ? structuredClone(sim.followers) : [],
      masterOrders: scripted ? structuredClone(sim.masterOrders) : [],
      followerOrders: scripted ? structuredClone(sim.followerOrders) : [],
    };
    snapshots[master] = snapshot;
    listeners.forEach((l) => l.snapshot?.({ master, snapshot }));
  };
  const step = () => {
    const mode = statusOf(MASTER).mode ?? 'dryRun';
    const events = SCRIPT[stepIndex % SCRIPT.length](mode, sim);
    stepIndex++;
    if (stepIndex % SCRIPT.length === 0) sim = { master: [], followers: [], masterOrders: [], followerOrders: [], nextSimId: sim.nextSimId };
    events.forEach((e) => push(e));
    publish(MASTER);
    const live = liveNow();
    listeners.forEach((l) => l.accounts?.(live));
  };
  /** What the account monitor reports: balances, equity, today's start and limits. */
  const liveNow = (): AccountLive[] => {
    // Open positions make the equity drift.
    const drift = sim.master.length ? Math.round(Math.sin(stepIndex) * 4200) / 100 : 0;
    const open = (login: number) => (login === MASTER ? sim.master.length : sim.followers.filter((f) => f.login === login).length);
    const scripted = new Set([MASTER, FOLLOWER_A, FOLLOWER_B]);
    const moves = (login: number): SymbolMove[] => {
      const symbols = [...new Set([...sim.master, ...sim.followers].filter((p) => p.login === login).map((p) => p.symbol))];
      return symbols.sort().map((symbol) => ({ symbol, distance: Math.round(drift * 5) / 10, unit: symbol === 'XAUUSD' ? 'points' : 'pips' }));
    };
    return ACCOUNTS.map((a) => {
      const equity = Math.round((a.equity! + (scripted.has(a.login!) ? drift : 0)) * 100) / 100;
      return { login: a.login!, balance: a.balance!, equity, openPositions: open(a.login!), risk: mockRisk(a.balance!, equity, BASIS[a.login!]), moves: moves(a.login!) };
    });
  };

  if (seedActivity) {
    const t0 = Date.now() - 60_000;
    push({ type: 'started', mode: 'dryRun', masterLogin: MASTER, followers: [FOLLOWER_A, FOLLOWER_B], masterPositions: 0, linkedPositions: 0 }, t0);
  }

  const sentNotifications: { title: string; body: string }[] = [];
  const openedUrls: string[] = [];
  let autostart = false;
  let updateReady = false;
  const restarts: number[] = [];
  const windowShownHandlers = new Set<() => void>();
  let maximized = false;
  const maximizedHandlers = new Set<(maximized: boolean) => void>();
  return {
    isDemo: true,
    sentNotifications,
    openedUrls,
    emitActivity: (event: EngineEvent) => push(event),
    emitAccountsLive: (live: AccountLive[]) => listeners.forEach((l) => l.accounts?.(live)),
    async appVersion() {
      return '0.1.0';
    },
    emitGoLive: (master: number) => listeners.forEach((l) => l.goLive?.(master)),
    restarts,
    async installUpdate() {
      await delay(300);
      updateReady = true;
      return this.checkForUpdate();
    },
    async restart() {
      if (anyRunning()) throw 'stop the copier before restarting';
      restarts.push(Date.now());
    },
    async uiReady() {},
    emitWindowShown: () => windowShownHandlers.forEach((h) => h()),
    async onWindowShown(handler) {
      windowShownHandlers.add(handler);
      return () => windowShownHandlers.delete(handler);
    },
    window: {
      async minimize() {},
      async toggleMaximize() {
        maximized = !maximized;
        maximizedHandlers.forEach((h) => h(maximized));
      },
      async close() {},
      async onMaximizedChange(handler) {
        maximizedHandlers.add(handler);
        handler(maximized);
        return () => maximizedHandlers.delete(handler);
      },
    },
    async checkForUpdate() {
      await delay(200);
      return {
        installable: opts.updateInstallable ?? true,
        ready: updateReady,
        current: '0.1.0',
        latest: {
          version: '0.2.0',
          url: 'https://github.com/talhaaslam01/ctrader-copier/releases/tag/v0.2.0',
          notes: '- Trade history and stats\n- Credentials stored in the Windows keychain',
          publishedAt: '2026-12-28T10:00:00Z',
        },
        updateAvailable: true,
      };
    },
    async openUrl(url) {
      openedUrls.push(url);
    },
    async notify(title, body) {
      sentNotifications.push({ title, body });
    },
    async setCloseToTray() {},
    async history(query) {
      await delay(150);
      return queryHistory(history, query);
    },
    async trayAvailable() {
      return opts.trayAvailable ?? true;
    },
    async autostartEnabled() {
      return autostart;
    },
    async setAutostart(enabled) {
      autostart = enabled;
    },
    async overview() {
      await delay(40);
      const token = signedIn ? { expiresAtMs: tokenExpiresAtMs, renewWithinDays: 7 } : null;
      return { dataDir: '~/.local/share/ctrader-copier (demo)', secretStorage: 'keychain', credentials, signedIn, token, settings, statuses: (settings?.sets ?? []).map((s) => statusOf(s.master)) };
    },
    async credentials() {
      return credentials;
    },
    async saveCredentials(input) {
      await delay();
      if (!input.clientId.trim() || !input.redirectUri.trim()) throw 'client ID and redirect URI are required';
      if (!input.clientSecret && !credentials.hasSecret) throw 'enter the client secret';
      credentials = { source: 'file', clientId: input.clientId.trim(), redirectUri: input.redirectUri.trim(), hasSecret: true };
    },
    async signIn() {
      await delay(1500);
      signedIn = true;
      tokenExpiresAtMs = Date.now() + 30 * 86_400_000;
      return ACCOUNTS.length;
    },
    async submitSignInUrl(url) {
      if (!url.includes('code=')) throw 'redirect URL has no `code` parameter';
    },
    async cancelSignIn() {},
    async signOut() {
      if (anyRunning()) throw 'stop every copy set before signing out';
      signedIn = false;
    },
    async accounts() {
      await delay(400);
      if (!signedIn) throw 'not signed in';
      return structuredClone(ACCOUNTS);
    },
    async settings() {
      return settings ? structuredClone(settings) : null;
    },
    async saveSettings(next) {
      await delay();
      const logins = next.sets.flatMap((s) => [s.master, ...s.followers.map((f) => f.login)]);
      const twice = logins.find((l, i) => logins.indexOf(l) !== i);
      if (twice != null) throw `copier.toml: account ${twice} can only be in one set`;
      if (next.sets.some((s) => s.followers.some((f) => !(f.multiplier > 0)))) throw 'copier.toml: multiplier must be > 0';
      if (Object.values(next.names ?? {}).some((n) => n.length > 60)) throw 'copier.toml: names must be at most 60 characters';
      settings = structuredClone(next);
    },
    async start(master, live) {
      const set = settings?.sets.find((s) => s.master === master);
      if (!set) throw `there is no copy set with master ${master}`;
      const current = statusOf(master);
      if (current.state === 'stopping') throw 'this set is still stopping';
      if (current.state !== 'stopped') throw 'this set is already running';
      const mode: Mode = live ? 'live' : 'dryRun';
      setStatus({ master, state: 'starting', mode, error: null, startedAtMs: null });
      await delay(600);
      const running = setStatus({ master, state: 'running', mode, error: null, startedAtMs: Date.now() });
      pausedSets.delete(master);
      push({ type: 'started', mode, masterLogin: master, followers: set.followers.filter((f) => f.enabled).map((f) => f.login), masterPositions: 0, linkedPositions: 0 });
      if (master === MASTER) {
        sim = { master: [], followers: [], masterOrders: [], followerOrders: [], nextSimId: 1 };
        stepIndex = 0;
        if (autoplay) {
          timer = setInterval(step, stepMs);
          setTimeout(step, 400);
        }
      }
      publish(master);
      return running;
    },
    async panic(master) {
      if (statusOf(master).state !== 'running') throw 'this set is not running';
      pausedSets.add(master);
      let n = 0;
      if (master === MASTER) {
        if (timer) clearInterval(timer);
        timer = null;
        n = sim.followers.length + sim.followerOrders.length;
        sim = { ...sim, followers: [], followerOrders: [] };
      }
      push({ type: 'warning', message: `PANIC: closing ${n} copied position(s)/order(s) and pausing copying until restart` });
      publish(master);
    },
    async stop(master) {
      const current = statusOf(master);
      if (current.state === 'stopped' || current.state === 'stopping') return current;
      // Like the app: "stopping" at once, "stopped" once the current step is
      // done, and the reply to this call may arrive after the "stopped" event.
      const reply = setStatus({ ...current, state: 'stopping' });
      setTimeout(() => {
        if (master === MASTER) {
          if (timer) clearInterval(timer);
          timer = null;
          sim = { master: [], followers: [], masterOrders: [], followerOrders: [], nextSimId: 1 };
        }
        pausedSets.delete(master);
        snapshots[master] = EMPTY_SNAPSHOT;
        listeners.forEach((l) => l.snapshot?.({ master, snapshot: EMPTY_SNAPSHOT }));
        setStatus(stoppedStatus(master));
      }, 300);
      await delay(450);
      return reply;
    },
    async status() {
      return (settings?.sets ?? []).map((s) => statusOf(s.master));
    },
    async snapshot() {
      return Object.entries(snapshots).map(([master, snapshot]) => ({ master: Number(master), snapshot }));
    },
    async activity() {
      return activity;
    },
    async subscribe(h) {
      listeners.add(h);
      // The account monitor reports soon after the app starts, copier running or not.
      setTimeout(() => listeners.has(h) && h.accounts?.(liveNow()), 50);
      return () => listeners.delete(h);
    },
  };
}

/** Advances the mock by one scripted step (for tests and screenshots). */
export const MOCK_LOGINS = { master: MASTER, followerA: FOLLOWER_A, followerB: FOLLOWER_B, master2: MASTER_2, followerC: FOLLOWER_C };
