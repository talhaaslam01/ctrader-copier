import { createContext, useCallback, useContext, useEffect, useMemo, useReducer, useRef, type ReactNode } from 'react';
import type { Backend } from '../api/backend';
import { errorMessage } from '../api/backend';
import type { AccountLive, AccountSummary, ActivityEntry, CopierSettings, CopierStatus, EngineSnapshot, Overview } from '../api/types';
import { EMPTY_SNAPSHOT, STOPPED } from '../api/types';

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
  status: CopierStatus;
  activity: ActivityEntry[];
  snapshot: EngineSnapshot;
  accounts: AccountSummary[] | null;
  /** Latest figures from the account monitor, by login. */
  live: Record<number, AccountLive>;
  accountsLoading: boolean;
  accountsError: string | null;
}

type Action =
  | { type: 'loaded'; overview: Overview; activity: ActivityEntry[]; snapshot: EngineSnapshot }
  | { type: 'overview'; overview: Overview }
  | { type: 'status'; status: CopierStatus }
  | { type: 'activity'; entry: ActivityEntry }
  | { type: 'snapshot'; snapshot: EngineSnapshot }
  | { type: 'accountsLoading' }
  | { type: 'accounts'; accounts: AccountSummary[] }
  | { type: 'accountsLive'; live: AccountLive[] }
  | { type: 'accountsError'; error: string }
  | { type: 'settings'; settings: CopierSettings };

const initial: State = {
  loaded: false,
  overview: null,
  status: STOPPED,
  activity: [],
  snapshot: EMPTY_SNAPSHOT,
  accounts: null,
  live: {},
  accountsLoading: false,
  accountsError: null,
};

/** The newer of two statuses (replies to commands can arrive after newer events). */
function newer(current: CopierStatus, next: CopierStatus): CopierStatus {
  return next.seq >= current.seq ? next : current;
}

function reducer(state: State, action: Action): State {
  switch (action.type) {
    case 'loaded':
      return { ...state, loaded: true, overview: action.overview, status: newer(state.status, action.overview.status), activity: action.activity, snapshot: action.snapshot };
    case 'overview':
      return { ...state, overview: action.overview, status: newer(state.status, action.overview.status) };
    case 'status':
      return { ...state, status: newer(state.status, action.status) };
    case 'activity':
      if (state.activity.some((e) => e.id === action.entry.id)) return state;
      return { ...state, activity: [...state.activity, action.entry].slice(-ACTIVITY_LIMIT) };
    case 'snapshot':
      return { ...state, snapshot: action.snapshot };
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
    case 'settings':
      return state.overview ? { ...state, overview: { ...state.overview, settings: action.settings } } : state;
  }
}

export interface CopierContextValue extends State {
  backend: Backend;
  refreshOverview(): Promise<void>;
  refreshAccounts(): Promise<void>;
  saveSettings(settings: CopierSettings): Promise<void>;
  start(live?: boolean, confirmLogin?: number): Promise<void>;
  stop(): Promise<void>;
  panic(): Promise<void>;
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
      });
      const [overview, activity, snapshot] = await Promise.all([backend.overview(), backend.activity(), backend.snapshot()]);
      if (cancelled) return;
      dispatch({ type: 'loaded', overview, activity, snapshot });
      if (overview.signedIn && overview.credentials.source !== 'none') void refreshAccounts();
    })();
    return () => {
      cancelled = true;
      unsubscribe?.();
    };
  }, [backend, refreshAccounts, quietRefreshAccounts]);

  const value = useMemo<CopierContextValue>(
    () => ({
      ...state,
      backend,
      refreshOverview,
      refreshAccounts,
      async saveSettings(settings) {
        await backend.saveSettings(settings);
        dispatch({ type: 'settings', settings });
      },
      async start(live = false, confirmLogin) {
        dispatch({ type: 'status', status: await backend.start(live, confirmLogin) });
      },
      async stop() {
        dispatch({ type: 'status', status: await backend.stop() });
      },
      async panic() {
        await backend.panic();
      },
    }),
    [state, backend, refreshOverview, refreshAccounts],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useCopier(): CopierContextValue {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error('useCopier must be used inside <CopierProvider>');
  return ctx;
}
