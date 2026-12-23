import { notifications } from '@mantine/notifications';
import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import type { Backend } from '../api/backend';
import { errorMessage } from '../api/backend';
import type { UpdateCheck } from '../api/types';

const CHECKED_AT = 'copier.updateCheckedAt';
const NOTIFIED = 'copier.updateNotified';
const AUTO = 'copier.updateAuto';
const DAY_MS = 86_400_000;
/** How often a long-running app looks whether a day has passed. */
const RECHECK_MS = 3_600_000;

interface UpdateState {
  current: string | null;
  result: UpdateCheck | null;
  checking: boolean;
  installing: boolean;
  error: string | null;
  /** Install updates without asking. */
  auto: boolean;
  setAuto(on: boolean): void;
  check(): Promise<void>;
  install(): Promise<void>;
  restart(): Promise<void>;
  download(): void;
}

const Ctx = createContext<UpdateState | null>(null);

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

/** Version info and updates: checked once a day or on demand, installed in the background unless turned off. */
export function UpdateProvider({ backend, children }: { backend: Backend; children: ReactNode }) {
  const [current, setCurrent] = useState<string | null>(null);
  const [result, setResult] = useState<UpdateCheck | null>(null);
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [auto, setAutoState] = useState(() => storage(AUTO) !== 'off');
  const autoRef = useRef(auto);
  const busy = useRef(false);

  const download = useCallback(() => {
    if (result?.latest) void backend.openUrl(result.latest.url);
  }, [backend, result]);

  /** One check or install at a time. */
  const exclusive = useCallback(async (fn: () => Promise<void>) => {
    if (busy.current) return;
    busy.current = true;
    setError(null);
    try {
      await fn();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      busy.current = false;
    }
  }, []);

  const installNow = useCallback(async () => {
    setInstalling(true);
    try {
      const r = await backend.installUpdate();
      setResult(r);
      notifications.show({ color: 'brand', title: `v${r.latest?.version} is installed`, message: 'It is used the next time the app starts.', autoClose: 10_000 });
    } finally {
      setInstalling(false);
    }
  }, [backend]);

  const install = useCallback(() => exclusive(installNow), [exclusive, installNow]);

  const check = useCallback(
    () =>
      exclusive(async () => {
        let r: UpdateCheck;
        setChecking(true);
        try {
          r = await backend.checkForUpdate();
        } finally {
          setChecking(false);
        }
        setResult(r);
        store(CHECKED_AT, String(Date.now()));
        if (!r.updateAvailable || !r.latest || r.ready) return;
        if (r.installable && autoRef.current) {
          await installNow();
        } else if (storage(NOTIFIED) !== r.latest.version) {
          store(NOTIFIED, r.latest.version);
          notifications.show({ color: 'brand', title: `Update available: v${r.latest.version}`, message: 'Get it from Settings → About & updates.', autoClose: 10_000 });
        }
      }),
    [backend, exclusive, installNow],
  );

  const setAuto = useCallback(
    (on: boolean) => {
      autoRef.current = on;
      setAutoState(on);
      store(AUTO, on ? 'on' : 'off');
      // An update that was only announced so far.
      if (on && result?.installable && !result.ready) void install();
    },
    [result, install],
  );

  const restart = useCallback(async () => {
    setError(null);
    try {
      await backend.restart();
    } catch (e) {
      setError(errorMessage(e));
    }
  }, [backend]);

  useEffect(() => {
    backend.appVersion().then(setCurrent, () => setCurrent(null));
    const checkDaily = () => {
      if (Date.now() - Number(storage(CHECKED_AT) ?? 0) > DAY_MS) void check();
    };
    checkDaily();
    const timer = setInterval(checkDaily, RECHECK_MS);
    return () => clearInterval(timer);
  }, [backend, check]);

  return <Ctx.Provider value={{ current, result, checking, installing, error, auto, setAuto, check, install, restart, download }}>{children}</Ctx.Provider>;
}

export function useUpdate(): UpdateState {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error('useUpdate must be used inside <UpdateProvider>');
  return ctx;
}
