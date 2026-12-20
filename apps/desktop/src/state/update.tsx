import { notifications } from '@mantine/notifications';
import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from 'react';
import type { Backend } from '../api/backend';
import { errorMessage } from '../api/backend';
import type { UpdateCheck } from '../api/types';

const CHECKED_AT = 'copier.updateCheckedAt';
const NOTIFIED = 'copier.updateNotified';
const DAY_MS = 86_400_000;

interface UpdateState {
  current: string | null;
  result: UpdateCheck | null;
  checking: boolean;
  error: string | null;
  check(): Promise<void>;
  download(): void;
}

const Ctx = createContext<UpdateState>({ current: null, result: null, checking: false, error: null, check: async () => {}, download: () => {} });

function storage(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function store(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // storage unavailable
  }
}

/** Version info and update checks: automatic once a day, or on demand. */
export function UpdateProvider({ backend, children }: { backend: Backend; children: ReactNode }) {
  const [current, setCurrent] = useState<string | null>(null);
  const [result, setResult] = useState<UpdateCheck | null>(null);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const download = useCallback(() => {
    if (result?.latest) void backend.openUrl(result.latest.url);
  }, [backend, result]);

  const check = useCallback(async () => {
    setChecking(true);
    setError(null);
    try {
      const r = await backend.checkForUpdate();
      setResult(r);
      store(CHECKED_AT, String(Date.now()));
      if (r.updateAvailable && r.latest && storage(NOTIFIED) !== r.latest.version) {
        store(NOTIFIED, r.latest.version);
        notifications.show({ color: 'brand', title: `Update available: v${r.latest.version}`, message: 'Download it from Settings → About & updates.', autoClose: 10_000 });
      }
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setChecking(false);
    }
  }, [backend]);

  useEffect(() => {
    backend.appVersion().then(setCurrent, () => setCurrent(null));
    const last = Number(storage(CHECKED_AT) ?? 0);
    if (Date.now() - last > DAY_MS) void check();
  }, [backend, check]);

  return <Ctx.Provider value={{ current, result, checking, error, check, download }}>{children}</Ctx.Provider>;
}

export function useUpdate(): UpdateState {
  return useContext(Ctx);
}
