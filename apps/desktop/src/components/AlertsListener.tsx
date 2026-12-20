import { useEffect, useRef } from 'react';
import { alertFor, chime, loadAlertPrefs } from '../lib/alerts';
import { useCopier } from '../state/CopierContext';

/** Notifies (and chimes) for new important activity; history loaded at startup is ignored. */
export function AlertsListener() {
  const { activity, backend, loaded } = useCopier();
  const lastSeen = useRef<number | null>(null);

  useEffect(() => {
    void backend.setCloseToTray(loadAlertPrefs().closeToTray);
  }, [backend]);

  useEffect(() => {
    if (!loaded) return;
    const newest = activity.length ? activity[activity.length - 1].id : 0;
    if (lastSeen.current === null) {
      lastSeen.current = newest;
      return;
    }
    const fresh = activity.filter((e) => e.id > lastSeen.current!);
    lastSeen.current = newest;
    const alerts = fresh.map(alertFor).filter((a) => a !== null);
    if (alerts.length === 0) return;
    const prefs = loadAlertPrefs();
    if (prefs.notifications) alerts.forEach((a) => void backend.notify(a.title, a.body));
    if (prefs.sound) chime();
  }, [activity, loaded, backend]);

  return null;
}
