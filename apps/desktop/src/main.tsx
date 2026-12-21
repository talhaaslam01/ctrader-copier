import '@fontsource-variable/inter';
import '@mantine/core/styles.css';
import '@mantine/charts/styles.css';
import '@mantine/notifications/styles.css';
import './styles.css';
import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import { createMockBackend } from './api/mock';
import { isTauri, tauriBackend } from './api/tauri';

// Inside the desktop app talk to Rust; in a plain browser use sample data.
// `?stepMs=300` speeds up the scripted demo (used by the e2e screenshots).
const stepMs = Number(new URLSearchParams(window.location.search).get('stepMs')) || undefined;
const backend = isTauri() ? tauriBackend : createMockBackend({ seedActivity: true, stepMs });

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <App backend={backend} />
  </React.StrictMode>,
);
