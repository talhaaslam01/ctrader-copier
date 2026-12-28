// Mirrors the JSON produced by the Rust side (copier-core + src-tauri/service.rs).

export type Mode = 'dryRun' | 'live';
export type RunState = 'stopped' | 'starting' | 'running' | 'stopping';

/** The run state of one copy set. */
export interface CopierStatus {
  /** The set: its master's login. */
  master: number;
  state: RunState;
  mode: Mode | null;
  /** Why the copier last stopped or failed to start. */
  error: string | null;
  startedAtMs: number | null;
  /** Increases with every change: a status older than the one shown is ignored. */
  seq: number;
}

export type CredentialsSource = 'env' | 'file' | 'none';

export interface CredentialsInfo {
  source: CredentialsSource;
  clientId: string;
  redirectUri: string;
  hasSecret: boolean;
}

export interface CredentialsInput {
  clientId: string;
  /** `null` keeps the saved secret. */
  clientSecret: string | null;
  redirectUri: string;
}

export type SlTpMode = 'absolute' | 'relative';

/** Same field names as copier.toml. */
export interface FollowerSettings {
  login: number;
  enabled: boolean;
  multiplier: number;
  sl_tp_mode: SlTpMode;
  max_slippage_pips: number | null;
  /** Copy a trade the master opened while the copier was offline only within this many pips. */
  missed_trade_max_pips: number | null;
  max_lots: number | null;
  /** FTMO account size for the loss limits; null = the account's first deposit, from cTrader. */
  account_size: number | null;
  /** % of account size; null = off. */
  daily_loss_limit_pct: number | null;
  max_loss_limit_pct: number | null;
  /** Stop copying new trades this many % before a limit. */
  loss_guard_buffer_pct: number;
  max_open_positions: number | null;
  symbols: string[] | null;
}

/** One master and the followers that copy it (identified by the master's login). */
export interface CopySet {
  name?: string | null;
  master: number;
  followers: FollowerSettings[];
}

export interface CopierSettings {
  /** Each account is in one set at most. */
  sets: CopySet[];
  /** Optional display names keyed by login (omitted when empty). */
  names?: Record<string, string>;
}

/** When the stored access token expires (the token itself never reaches the UI). */
export interface TokenStatus {
  expiresAtMs: number;
  /** The app renews the token once fewer than this many days remain. */
  renewWithinDays: number;
}

/** Where the sign-in and client secret are kept. */
export type SecretStorage = 'keychain' | 'files';

export interface Overview {
  dataDir: string;
  secretStorage: SecretStorage;
  credentials: CredentialsInfo;
  signedIn: boolean;
  token: TokenStatus | null;
  settings: CopierSettings | null;
  /** One per copy set. */
  statuses: CopierStatus[];
}

/** Live figures pushed by the app's account monitor (about once a second). */
export interface AccountLive {
  login: number;
  balance: number;
  equity: number;
  openPositions: number;
  /** Today's start and the FTMO limits, once known (every account, master included). */
  risk: RiskStatus | null;
  /** How far the open positions are in profit, per symbol (once prices are known). */
  moves: SymbolMove[];
}

/** A price distance, positive in profit. */
export interface PriceMove {
  distance: number;
  /** "points" for symbols whose pip is a whole unit of price (indices, metals, crypto). */
  unit: 'pips' | 'points';
}

/** Entry to the current price, volume-weighted over the symbol's positions. */
export interface SymbolMove extends PriceMove {
  symbol: string;
}

export interface AccountSummary {
  login: number | null;
  ctidTraderAccountId: number;
  environment: 'live' | 'demo';
  broker: string | null;
  accountType: string;
  balance: number | null;
  /** Balance plus open positions' unrealized P/L. */
  equity: number | null;
  openPositions: number | null;
  /** Deposit currency, e.g. "USD". */
  currency: string | null;
  leverage: number | null;
  error: string | null;
}

export type NoticeKind = 'skipped' | 'adjusted' | 'info';

export type EngineEvent =
  | { type: 'started'; mode: Mode; masterLogin: number; followers: number[]; masterPositions: number; linkedPositions: number }
  | { type: 'masterChange'; description: string }
  | { type: 'action'; mode: Mode; login: number; description: string }
  | { type: 'actionFailed'; login: number; description: string; error: string }
  | { type: 'notice'; login: number; kind: NoticeKind; message: string }
  | { type: 'followerFilled'; login: number; masterPositionId: number; positionId: number; latencyMs: number | null }
  | { type: 'warning'; message: string }
  | { type: 'reconnecting'; attempt: number; delaySecs: number; reason: string }
  | { type: 'reconnected'; attempts: number };

export type ActivityEntry = EngineEvent & { id: number; timeMs: number };

export type Side = 'Buy' | 'Sell';

export interface TpLevelView {
  price: number;
  lots: number;
}

export interface PositionView {
  login: number;
  positionId: number;
  /** A dry-run copy that only exists in the simulation. */
  simulated: boolean;
  symbol: string;
  side: Side;
  lots: number;
  entry: number | null;
  stopLoss: number | null;
  takeProfit: number | null;
  tpLevels: TpLevelView[];
  breakEven: { triggerPips: number; extraPips: number } | null;
  trailing: boolean;
  /** For follower positions: the master position they copy. */
  copiedFrom: number | null;
}

export type PendingKind = 'limit' | 'stop' | 'stopLimit';

export interface OrderView {
  login: number;
  orderId: number;
  simulated: boolean;
  symbol: string;
  side: Side;
  kind: PendingKind;
  lots: number;
  price: number;
  stopLoss: number | null;
  takeProfit: number | null;
  expiresAtMs: number | null;
  /** Master: the position the order fills into. Follower: the master position it copies. */
  positionId: number | null;
}

/** FTMO loss-limit state of one account. */
export interface RiskStatus {
  balance: number;
  equity: number;
  dayStartBalance: number;
  accountSize: number;
  /** Where the account size came from. */
  accountSizeSource: 'settings' | 'initialDeposit' | 'startingBalance';
  dailyFloor: number | null;
  maxFloor: number | null;
  /** Share of the allowance used, in percent (100 = limit reached). */
  dailyUsedPct: number | null;
  maxUsedPct: number | null;
  /** Why new copies are (or would be) blocked, if they are. */
  blocked: string | null;
}

/** A follower's loss-limit state as the running copier sees it (its guard). */
export interface RiskView extends RiskStatus {
  login: number;
}

export interface EngineSnapshot {
  mode: Mode;
  master: PositionView[];
  followers: PositionView[];
  masterOrders: OrderView[];
  followerOrders: OrderView[];
  risk: RiskView[];
  /** The panic button was used; no new copies until restart. */
  paused: boolean;
}

export const stoppedStatus = (master: number): CopierStatus => ({ master, state: 'stopped', mode: null, error: null, startedAtMs: null, seq: 0 });
export const EMPTY_SNAPSHOT: EngineSnapshot = { mode: 'dryRun', master: [], followers: [], masterOrders: [], followerOrders: [], risk: [], paused: false };

/** The positions one copy set's engine tracks. */
export interface SetSnapshot {
  master: number;
  snapshot: EngineSnapshot;
}

export interface ReleaseInfo {
  version: string;
  url: string;
  notes: string;
  publishedAt: string | null;
}

export interface UpdateCheck {
  current: string;
  latest: ReleaseInfo | null;
  updateAvailable: boolean;
  /** The app can install it itself (else: download page). */
  installable: boolean;
  /** Installed; used from the next start. */
  ready: boolean;
}

// ---- trade history (from cTrader's deal history + history.db) ----------------

export type HistoryPeriod = 'today' | 'week';

export interface TradeHistoryQuery {
  /** One account's login, or null for the master and all followers. */
  account: number | null;
  period: HistoryPeriod;
}

/** A closed trade (one closing deal) as cTrader reports it. */
export interface TradeRow {
  login: number;
  positionId: number;
  symbol: string;
  side: 'Buy' | 'Sell';
  lots: number;
  openPrice: number | null;
  closePrice: number | null;
  closedMs: number;
  /** Entry to exit, before costs; null if the prices or the symbol are unknown. */
  priceMove: PriceMove | null;
  /** Commission, swap and fees (usually negative). */
  costs: number;
  netPnl: number;
  /** Follower trade: the master position it copied. */
  copyOf: number | null;
  /** Master trade: how many follower copies were made. */
  copies: number;
}

export interface CopyStats {
  copies: number;
  avgSlippagePips: number | null;
  maxSlippagePips: number | null;
  latencyMedianMs: number | null;
  latencyP95Ms: number | null;
  missed: number;
}

export interface AccountHistory {
  login: number;
  trades: number;
  wins: number;
  losses: number;
  netPnl: number;
  costs: number;
  /** Followers only. */
  copy: CopyStats | null;
}

/** A master trade that was not copied to a follower. */
export interface SkipRecord {
  id: number;
  mode: Mode;
  followerLogin: number;
  masterPositionId: number;
  symbol: string | null;
  reason: string;
  timeMs: number;
}

export interface LatencyPoint {
  timeMs: number;
  login: number;
  symbol: string;
  latencyMs: number;
}

export interface TradeHistory {
  sinceMs: number;
  /** Master first, then followers. */
  accounts: AccountHistory[];
  /** Newest first, at most 500. */
  trades: TradeRow[];
  skips: SkipRecord[];
  /** Live copies, oldest first. */
  latency: LatencyPoint[];
}
