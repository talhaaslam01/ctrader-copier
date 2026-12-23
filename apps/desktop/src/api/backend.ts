import type { AccountLive, AccountSummary, ActivityEntry, CopierSettings, CopierStatus, CredentialsInfo, CredentialsInput, Overview, SetSnapshot, TradeHistory, TradeHistoryQuery, UpdateCheck } from './types';

export interface BackendHandlers {
  activity?: (entry: ActivityEntry) => void;
  /** Positions of one copy set. */
  snapshot?: (snapshot: SetSnapshot) => void;
  status?: (status: CopierStatus) => void;
  /** Live balance and equity, while signed in. */
  accounts?: (live: AccountLive[]) => void;
}

/** Everything the UI can ask of the app. Implemented by Tauri and by the mock. */
export interface Backend {
  /** True for the in-browser mock with sample data. */
  readonly isDemo: boolean;
  overview(): Promise<Overview>;
  credentials(): Promise<CredentialsInfo>;
  saveCredentials(input: CredentialsInput): Promise<void>;
  /** Opens the browser and resolves with the number of granted accounts. */
  signIn(): Promise<number>;
  submitSignInUrl(url: string): Promise<void>;
  cancelSignIn(): Promise<void>;
  signOut(): Promise<void>;
  accounts(): Promise<AccountSummary[]>;
  settings(): Promise<CopierSettings | null>;
  saveSettings(settings: CopierSettings): Promise<void>;
  /** Starts one copy set (by its master's login), in dry run unless `live`. */
  start(master: number, live: boolean): Promise<CopierStatus>;
  stop(master: number): Promise<CopierStatus>;
  /** Close all of a set's copies, cancel its pending copies and pause it. */
  panic(master: number): Promise<void>;
  status(): Promise<CopierStatus[]>;
  snapshot(): Promise<SetSnapshot[]>;
  activity(): Promise<ActivityEntry[]>;
  /** Shows a desktop notification (asks for permission the first time). */
  notify(title: string, body: string): Promise<void>;
  /** Whether closing the window keeps the copier running in the tray. */
  setCloseToTray(enabled: boolean): Promise<void>;
  /** Closed trades and P/L from cTrader, with copy details. */
  history(query: TradeHistoryQuery): Promise<TradeHistory>;
  /** Whether a tray icon is visible (false e.g. under WSLg, where closing the window quits). */
  trayAvailable(): Promise<boolean>;
  /** Start with Windows; `null` when not supported (e.g. in a browser). */
  autostartEnabled(): Promise<boolean | null>;
  setAutostart(enabled: boolean): Promise<void>;
  appVersion(): Promise<string>;
  /** Asks GitHub whether a newer release exists. */
  checkForUpdate(): Promise<UpdateCheck>;
  /** Opens a link in the default browser. */
  openUrl(url: string): Promise<void>;
  /** Subscribes to live updates; resolves with an unsubscribe function. */
  subscribe(handlers: BackendHandlers): Promise<() => void>;
}

/** Turns whatever a command rejected with into a readable message. */
export function errorMessage(e: unknown): string {
  if (typeof e === 'string') return e;
  if (e instanceof Error) return e.message;
  return JSON.stringify(e);
}
