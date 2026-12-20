import { createContext, useCallback, useContext, useEffect, useMemo, useReducer, type ReactNode } from 'react';
import type { Backend } from '../api/backend';
import { errorMessage } from '../api/backend';
import type { AccountSummary, ActivityEntry, CopierSettings, CopierStatus, EngineSnapshot, Overview } from '../api/types';
import { EMPTY_SNAPSHOT, STOPPED } from '../api/types';

const ACTIVITY_LIMIT = 2000;

interface State {
  loaded: boolean;
  overview: Overview | null;
  status: CopierStatus;
  activity: ActivityEntry[];
  snapshot: EngineSnapshot;
  accounts: AccountSummary[] | null;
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
  | { type: 'accountsError'; error: string }
  | { type: 'settings'; settings: CopierSettings };

const initial: State = {
  loaded: false,
  overview: null,
  status: STOPPED,
  activity: [],
  snapshot: EMPTY_SNAPSHOT,
  accounts: null,
  accountsLoading: false,
  accountsError: null,
};

function reducer(state: State, action: Action): State {
  switch (action.type) {
    case 'loaded':
      return { ...state, loaded: true, overview: action.overview, status: action.overview.status, activity: action.activity, snapshot: action.snapshot };
    case 'overview':
      return { ...state, overview: action.overview, status: action.overview.status };
    case 'status':
      return { ...state, status: action.status };
    case 'activity':
      if (state.activity.some((e) => e.id === action.entry.id)) return state;
      return { ...state, activity: [...state.activity, action.entry].slice(-ACTIVITY_LIMIT) };
    case 'snapshot':
      return { ...state, snapshot: action.snapshot };
    case 'accountsLoading':
      return { ...state, accountsLoading: true, accountsError: null };
    case 'accounts':
      return { ...state, accounts: action.accounts, accountsLoading: false, accountsError: null };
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

  useEffect(() => {
    let unsubscribe: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      unsubscribe = await backend.subscribe({
        activity: (entry) => dispatch({ type: 'activity', entry }),
        snapshot: (snapshot) => dispatch({ type: 'snapshot', snapshot }),
        status: (status) => dispatch({ type: 'status', status }),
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
  }, [backend, refreshAccounts]);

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
