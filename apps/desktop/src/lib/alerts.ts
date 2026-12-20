import type { ActivityEntry } from '../api/types';

export interface AlertPrefs {
  notifications: boolean;
  sound: boolean;
  /** Closing the window keeps the copier running in the tray. */
  closeToTray: boolean;
}

const KEY = 'copier.alerts';
export const DEFAULT_ALERT_PREFS: AlertPrefs = { notifications: true, sound: true, closeToTray: true };

export function loadAlertPrefs(): AlertPrefs {
  try {
    return { ...DEFAULT_ALERT_PREFS, ...JSON.parse(window.localStorage.getItem(KEY) ?? '{}') };
  } catch {
    return DEFAULT_ALERT_PREFS;
  }
}

export function saveAlertPrefs(prefs: AlertPrefs) {
  try {
    window.localStorage.setItem(KEY, JSON.stringify(prefs));
  } catch {
    // storage unavailable
  }
}

/** The notification for an activity entry, or null if it isn't important enough. */
export function alertFor(e: ActivityEntry): { title: string; body: string } | null {
  switch (e.type) {
    case 'actionFailed':
      return { title: 'Copy failed', body: `${e.login}: ${e.description} (${e.error})` };
    case 'warning':
      return { title: 'cTrader Copier', body: e.message };
    case 'reconnecting':
      return e.attempt === 1 ? { title: 'Connection lost', body: `Reconnecting… (${e.reason})` } : null;
    case 'reconnected':
      return { title: 'Reconnected', body: 'Back online and re-synced with the accounts.' };
    default:
      return null;
  }
}

let audio: AudioContext | null = null;

/** A short two-tone chime (no sound files needed). */
export function chime() {
  try {
    audio = audio ?? new AudioContext();
    const now = audio.currentTime;
    [880, 660].forEach((freq, i) => {
      const osc = audio!.createOscillator();
      const gain = audio!.createGain();
      osc.frequency.value = freq;
      gain.gain.setValueAtTime(0.0001, now + i * 0.16);
      gain.gain.exponentialRampToValueAtTime(0.15, now + i * 0.16 + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + i * 0.16 + 0.15);
      osc.connect(gain).connect(audio!.destination);
      osc.start(now + i * 0.16);
      osc.stop(now + i * 0.16 + 0.16);
    });
  } catch {
    // no audio available
  }
}
