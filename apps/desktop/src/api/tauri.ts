import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { disable, enable, isEnabled } from '@tauri-apps/plugin-autostart';
import { isPermissionGranted, requestPermission, sendNotification } from '@tauri-apps/plugin-notification';
import { openUrl } from '@tauri-apps/plugin-opener';
import type { Backend, BackendHandlers } from './backend';
import type { AccountLive, ActivityEntry, CopierStatus, SetSnapshot } from './types';

/** Must match `events` in src-tauri/src/lib.rs. */
const EVENTS = { activity: 'copier:activity', snapshot: 'copier:snapshot', status: 'copier:status', accounts: 'copier:accounts', goLive: 'copier:go-live', windowShown: 'app:window-shown' } as const;

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export const tauriBackend: Backend = {
  isDemo: false,
  overview: () => invoke('overview'),
  credentials: () => invoke('credentials'),
  saveCredentials: (input) => invoke('save_credentials', { input }),
  signIn: () => invoke('sign_in'),
  submitSignInUrl: (url) => invoke('submit_sign_in_url', { url }),
  cancelSignIn: () => invoke('cancel_sign_in'),
  signOut: () => invoke('sign_out'),
  accounts: () => invoke('accounts'),
  settings: () => invoke('settings'),
  saveSettings: (settings) => invoke('save_settings', { settings }),
  start: (master, live) => invoke('start_copier', { master, live }),
  stop: (master) => invoke('stop_copier', { master }),
  panic: (master) => invoke('panic_copier', { master }),
  status: () => invoke('status'),
  snapshot: () => invoke('snapshot'),
  activity: () => invoke('activity'),
  async notify(title, body) {
    let granted = await isPermissionGranted();
    if (!granted) granted = (await requestPermission()) === 'granted';
    if (granted) sendNotification({ title, body });
  },
  setCloseToTray: (enabled) => invoke('set_close_to_tray', { enabled }),
  trayAvailable: () => invoke('tray_available'),
  history: (query) => invoke('history', { query }),
  appVersion: () => invoke('app_version'),
  checkForUpdate: () => invoke('check_for_update'),
  installUpdate: () => invoke('install_update'),
  restart: () => invoke('restart_app'),
  uiReady: () => invoke('ui_ready'),
  onWindowShown: (handler) => listen(EVENTS.windowShown, () => handler()),
  window: {
    minimize: () => getCurrentWindow().minimize(),
    toggleMaximize: () => getCurrentWindow().toggleMaximize(),
    close: () => getCurrentWindow().close(),
    async onMaximizedChange(handler) {
      const w = getCurrentWindow();
      const report = async () => handler(await w.isMaximized());
      const unlisten = await w.onResized(() => void report());
      await report();
      return unlisten;
    },
  },
  openUrl: (url) => openUrl(url),
  autostartEnabled: () => isEnabled(),
  setAutostart: (enabled) => (enabled ? enable() : disable()),
  async subscribe(h: BackendHandlers) {
    const unlisten = await Promise.all([
      listen<ActivityEntry>(EVENTS.activity, (e) => h.activity?.(e.payload)),
      listen<SetSnapshot>(EVENTS.snapshot, (e) => h.snapshot?.(e.payload)),
      listen<CopierStatus>(EVENTS.status, (e) => h.status?.(e.payload)),
      listen<AccountLive[]>(EVENTS.accounts, (e) => h.accounts?.(e.payload)),
      listen<number>(EVENTS.goLive, (e) => h.goLive?.(e.payload)),
    ]);
    return () => unlisten.forEach((u) => u());
  },
};
