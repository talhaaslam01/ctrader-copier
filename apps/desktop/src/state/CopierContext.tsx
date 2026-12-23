import { createContext, useCallback, useContext, useEffect, useMemo, useReducer, useRef, type ReactNode } from 'react';
import type { Backend } from '../api/backend';
import { errorMessage } from '../api/backend';
import type { AccountLive, AccountSummary, ActivityEntry, CopierSettings, CopierStatus, EngineSnapshot, Overview, SetSnapshot } from '../api/types';
import { EMPTY_SNAPSHOT, stoppedStatus } from '../api/types';

const ACTIVITY_LIMIT = 2000;
/** Balances are reloaded this long after trade activity (lets bursts settle)… */
export const BALANCE_REFRESH_DELAY_MS = 1500;
/** …and fully at this interval while the window is visible (live figures come from the account monitor). */
export const BALANCE_REFRESH_INTERVAL_MS = 5 * 60_000;

/** Activity after which account balances may have changed. */
function changesBalances(e: ActivityEntry): boolean {
  return e.type === 'masterChange' || e.type === 'followerFilled' || (e.type === 'action' && e.mode === 'live');
}

interface State {
  loaded: boolean;
  overview: Overview | null;
  /** Run state per copy set (by master login). */
  statuses: Record<number, CopierStatus>;
  activity: ActivityEntry[];
  /** Positions per copy set (by master login). */
  snapshots: Record<number, EngineSnapshot>;
  accounts: AccountSummary[] | null;
  /** Latest figures from the account monitor, by login. */
  live: Record<number, AccountLive>;
  accountsLoading: boolean;
  accountsError: string | null;
  /** Set whose "Go live…" was chosen in the tray, until its dialog opens. */
  goLiveRequest: number | null;
}

type Action =
  | { type: 'loaded'; overview: Overview; activity: ActivityEntry[]; snapshots: SetSnapshot[] }
  | { type: 'overview'; overview: Overview }
  | { type: 'status'; status: CopierStatus }
  | { type: 'activity'; entry: ActivityEntry }
  | { type: 'snapshot'; snapshot: SetSnapshot }
  | { type: 'accountsLoading' }
  | { type: 'accounts'; accounts: AccountSummary[] }
  | { type: 'accountsLive'; live: AccountLive[] }
  | { type: 'accountsError'; error: string }
  | { type: 'settings'; settings: CopierSettings }
  | { type: 'goLive'; master: number | null };

const initial: State = {
  loaded: false,
  overview: null,
  statuses: {},
  activity: [],
  snapshots: {},
  accounts: null,
  live: {},
  accountsLoading: false,
  accountsError: null,
  goLiveRequest: null,
};

/** Applies statuses that are newer than what is shown (replies to commands can arrive after newer events). */
function withStatuses(current: Record<number, CopierStatus>, next: CopierStatus[]): Record<number, CopierStatus> {
  const out = { ...current };
  for (const s of next) {
    const shown = out[s.master];
    if (!shown || s.seq >= shown.seq) out[s.master] = s;
  }
  return out;
}

/** After an overview: its statuses, keeping sets that are still running but no longer configured. */
function fromOverview(current: Record<number, CopierStatus>, overview: Overview): Record<number, CopierStatus> {
  const merged = withStatuses(current, overview.statuses);
  const listed = new Set(overview.statuses.map((s) => s.master));
  return Object.fromEntries(Object.entries(merged).filter(([m, s]) => listed.has(Number(m)) || s.state !== 'stopped'));
}

/** Every set's positions together (for pages listing all positions). */
export function mergeSnapshots(snapshots: Record<number, EngineSnapshot>): EngineSnapshot {
  const all = Object.values(snapshots);
  if (all.length === 0) return EMPTY_SNAPSHOT;
  return {
    mode: all.some((s) => s.mode === 'dryRun' && (s.master.length || s.masterOrders.length)) ? 'dryRun' : (all.find((s) => s.master.length)?.mode ?? all[0].mode),
    master: all.flatMap((s) => s.master),
    followers: all.flatMap((s) => s.followers),
    masterOrders: all.flatMap((s) => s.masterOrders),
    followerOrders: all.flatMap((s) => s.followerOrders),
    risk: all.flatMap((s) => s.risk),
    paused: all.some((s) => s.paused),
  };
}

/** How many sets run, and how. */
export interface RunSummary {
  running: number;
  live: number;
  dryRun: number;
  /** Starting or stopping. */
  busy: number;
}

function reducer(state: State, action: Action): State {
  switch (action.type) {
    case 'loaded':
      return {
        ...state,
        loaded: true,
        overview: action.overview,
        statuses: fromOverview(state.statuses, action.overview),
        activity: action.activity,
        snapshots: { ...Object.fromEntries(action.snapshots.map((s) => [s.master, s.snapshot])), ...state.snapshots },
      };
    case 'overview':
      return { ...state, overview: action.overview, statuses: fromOverview(state.statuses, action.overview) };
    case 'status':
      return { ...state, statuses: withStatuses(state.statuses, [action.status]) };
    case 'activity':
      if (state.activity.some((e) => e.id === action.entry.id)) return state;
      return { ...state, activity: [...state.activity, action.entry].slice(-ACTIVITY_LIMIT) };
    case 'snapshot':
      return { ...state, snapshots: { ...state.snapshots, [action.snapshot.master]: action.snapshot.snapshot } };
    case 'accountsLoading':
      return { ...state, accountsLoading: true, accountsError: null };
    case 'accounts':
      return { ...state, accounts: action.accounts, accountsLoading: false, accountsError: null };
    case 'accountsLive': {
      const live = Object.fromEntries(action.live.map((a) => [a.login, a]));
      if (!state.accounts) return { ...state, live };
      const byLogin = new Map(action.live.map((a) => [a.login, a]));
      const accounts = state.accounts.map((a) => {
        const live = a.login != null ? byLogin.get(a.login) : undefined;
        return live ? { ...a, balance: live.balance, equity: live.equity, openPositions: live.openPositions } : a;
      });
      return { ...state, accounts, live };
    }
    case 'accountsError':
      return { ...state, accountsLoading: false, accountsError: action.error };
    case 'goLive':
      return { ...state, goLiveRequest: action.master };
    case 'settings':
      return state.overview ? { ...state, overview: { ...state.overview, settings: action.settings } } : state;
  }
}

export interface CopierContextValue extends State {
  backend: Backend;
  /** Every set's positions together. */
  snapshot: EngineSnapshot;
  summary: RunSummary;
  statusOf(master: number): CopierStatus;
  snapshotOf(master: number): EngineSnapshot;
  refreshOverview(): Promise<void>;
  refreshAccounts(): Promise<void>;
  saveSettings(settings: CopierSettings): Promise<void>;
  /** Starts one copy set (by its master's login), in dry run unless `live`. */
  start(master: number, live?: boolean): Promise<void>;
  stop(master: number): Promise<void>;
  panic(master: number): Promise<void>;
  clearGoLiveRequest(): void;
}

const Ctx = createContext<CopierContextValue | null>(null);

export function CopierProvider({ backend, children }: { backend: Backend; children: ReactNode }) {
  const [state, dispatch] = useReducer(reducer, initial);

  const refreshAccounts = useCallback(async () => {
    dispatch({ type: 'accountsLoading' });
    try {
      dispatch({ type: 'accounts', accounts: await backend.accounts() });
    } catch (e) {
      dispatch({ type: 'accountsError', error: errorMessage(e) });
    }
    // Connecting may have renewed the access token; pick up the new expiry.
    dispatch({ type: 'overview', overview: await backend.overview() });
  }, [backend]);

  const refreshOverview = useCallback(async () => {
    dispatch({ type: 'overview', overview: await backend.overview() });
  }, [backend]);

  // Background reload of balances: no spinner, and a failure keeps the last
  // figures (the Refresh button reports errors). Requests that arrive while
  // one is running are folded into one more run.
  const signedIn = useRef(false);
  useEffect(() => {
    signedIn.current = !!state.overview?.signedIn && state.overview.credentials.source !== 'none';
  }, [state.overview]);
  const refreshing = useRef(false);
  const again = useRef(false);
  const quietRefreshAccounts = useCallback(async () => {
    if (!signedIn.current) return;
    if (refreshing.current) {
      again.current = true;
      return;
    }
    refreshing.current = true;
    try {
      do {
        again.current = false;
        try {
          dispatch({ type: 'accounts', accounts: await backend.accounts() });
        } catch {
          // keep the last figures
        }
      } while (again.current);
    } finally {
      refreshing.current = false;
    }
  }, [backend]);

  const balanceTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    const every = setInterval(() => {
      if (document.visibilityState === 'visible') void quietRefreshAccounts();
    }, BALANCE_REFRESH_INTERVAL_MS);
    return () => {
      clearInterval(every);
      if (balanceTimer.current) clearTimeout(balanceTimer.current);
    };
  }, [quietRefreshAccounts]);

  useEffect(() => {
    let unsubscribe: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      unsubscribe = await backend.subscribe({
        activity: (entry) => {
          dispatch({ type: 'activity', entry });
          if (changesBalances(entry)) {
            if (balanceTimer.current) clearTimeout(balanceTimer.current);
            balanceTimer.current = setTimeout(() => void quietRefreshAccounts(), BALANCE_REFRESH_DELAY_MS);
          }
        },
        snapshot: (snapshot) => dispatch({ type: 'snapshot', snapshot }),
        status: (status) => dispatch({ type: 'status', status }),
        accounts: (live) => dispatch({ type: 'accountsLive', live }),
        goLive: (master) => dispatch({ type: 'goLive', master }),
      });
      const [overview, activity, snapshots] = await Promise.all([backend.overview(), backend.activity(), backend.snapshot()]);
      if (cancelled) return;
      dispatch({ type: 'loaded', overview, activity, snapshots });
      if (overview.signedIn && overview.credentials.source !== 'none') void refreshAccounts();
    })();
    return () => {
      cancelled = true;
      unsubscribe?.();
    };
  }, [backend, refreshAccounts, quietRefreshAccounts]);

  const snapshot = useMemo(() => mergeSnapshots(state.snapshots), [state.snapshots]);
  const summary = useMemo<RunSummary>(() => {
    const all = Object.values(state.statuses);
    const running = all.filter((s) => s.state === 'running');
    return {
      running: running.length,
      live: running.filter((s) => s.mode === 'live').length,
      dryRun: running.filter((s) => s.mode !== 'live').length,
      busy: all.filter((s) => s.state === 'starting' || s.state === 'stopping').length,
    };
  }, [state.statuses]);

  const value = useMemo<CopierContextValue>(
    () => ({
      ...state,
      backend,
      snapshot,
      summary,
      statusOf: (master) => state.statuses[master] ?? stoppedStatus(master),
      snapshotOf: (master) => state.snapshots[master] ?? EMPTY_SNAPSHOT,
      refreshOverview,
      refreshAccounts,
      async saveSettings(settings) {
        await backend.saveSettings(settings);
        dispatch({ type: 'settings', settings });
        // New or removed sets get (or lose) their status.
        dispatch({ type: 'overview', overview: await backend.overview() });
      },
      async start(master, live = false) {
        dispatch({ type: 'status', status: await backend.start(master, live) });
      },
      async stop(master) {
        dispatch({ type: 'status', status: await backend.stop(master) });
      },
      clearGoLiveRequest: () => dispatch({ type: 'goLive', master: null }),
      async panic(master) {
        await backend.panic(master);
      },
    }),
    [state, backend, snapshot, summary, refreshOverview, refreshAccounts],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useCopier(): CopierContextValue {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error('useCopier must be used inside <CopierProvider>');
  return ctx;
}
