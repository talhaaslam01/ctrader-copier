import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { Backend, BackendHandlers } from './backend';
import type { ActivityEntry, CopierStatus, EngineSnapshot } from './types';

/** Must match `events` in src-tauri/src/lib.rs. */
const EVENTS = { activity: 'copier:activity', snapshot: 'copier:snapshot', status: 'copier:status' } as const;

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
  start: (live, confirmLogin) => invoke('start_copier', { live, confirmLogin: confirmLogin ?? null }),
  stop: () => invoke('stop_copier'),
  panic: () => invoke('panic_copier'),
  status: () => invoke('status'),
  snapshot: () => invoke('snapshot'),
  activity: () => invoke('activity'),
  async subscribe(h: BackendHandlers) {
    const unlisten = await Promise.all([
      listen<ActivityEntry>(EVENTS.activity, (e) => h.activity?.(e.payload)),
      listen<EngineSnapshot>(EVENTS.snapshot, (e) => h.snapshot?.(e.payload)),
      listen<CopierStatus>(EVENTS.status, (e) => h.status?.(e.payload)),
    ]);
    return () => unlisten.forEach((u) => u());
  },
};
