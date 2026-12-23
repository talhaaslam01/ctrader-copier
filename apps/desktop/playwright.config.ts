import { defineConfig } from '@playwright/test';

// End-to-end checks of the built UI in a browser, using the mock backend
// (no Tauri, no cTrader). Screenshots go to $SCREENSHOT_DIR or test-results/screens.
export default defineConfig({
  testDir: './e2e',
  timeout: 60_000,
  use: {
    baseURL: 'http://localhost:4173',
    viewport: { width: 1320, height: 860 },
    colorScheme: 'dark',
    // Show scrollbars: they are styled by the app.
    launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] },
  },
  webServer: { command: 'npx vite build && npx vite preview --port 4173 --strictPort', url: 'http://localhost:4173', reuseExistingServer: false, timeout: 120_000 },
});
