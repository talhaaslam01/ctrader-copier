import { expect, test, type Page } from '@playwright/test';

const dir = process.env.SCREENSHOT_DIR ?? 'test-results/screens';
const shot = (page: Page, name: string) => page.screenshot({ path: `${dir}/${name}.png`, fullPage: true });

test('every page renders without errors, in dark and light themes', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));

  await page.goto('/?stepMs=300');
  await expect(page.getByTestId('copier-state')).toHaveText('Stopped');
  await expect(page.getByText('5100001').first()).toBeVisible();
  // Account cards (with live figures and limits) show while the copier is stopped.
  await expect(page.getByTestId('today-5100001')).toBeVisible();
  await shot(page, '01-dashboard-stopped-dark');

  await page.getByRole('button', { name: 'Start dry run' }).click();
  await expect(page.getByTestId('copier-state')).toHaveText('Dry run');
  // Let the scripted demo open three master trades and amend one.
  await expect(page.getByText(/master changed #1001/i).first()).toBeVisible({ timeout: 10_000 });
  await shot(page, '02-dashboard-dry-run-dark');

  await page.getByRole('link', { name: 'Positions' }).or(page.getByText('Positions', { exact: true })).first().click();
  await expect(page.getByTestId('master-position-1001')).toBeVisible();
  await expect(page.getByTestId('master-order-7001')).toBeVisible();
  await shot(page, '03-positions-dark');

  await page.getByText('History', { exact: true }).first().click();
  // Every account's closed trades and P/L (cTrader), copies linked to master trades.
  await expect(page.getByTestId('history-account-5100001')).toBeVisible();
  await expect(page.getByTestId('history-account-5100002')).toBeVisible();
  await expect(page.getByTestId('latency-chart')).toBeVisible();
  await shot(page, '03b-history-dark');
  // One follower: its stats and trades only.
  await page.getByRole('combobox', { name: 'Account' }).click();
  await page.getByRole('option', { name: /5100003/ }).click();
  await expect(page.getByTestId('history-account-5100002')).toHaveCount(0);
  await expect(page.getByTestId('stat-net-pnl')).toBeVisible();
  await expect(page.locator('[data-testid^="trade-"]').first()).toContainText('5100003');
  await expect(page.locator('[data-testid^="trade-5100002-"]')).toHaveCount(0);
  await page.getByRole('tab', { name: /Missed copies/ }).click();
  await expect(page.getByText(/max open positions/i)).toBeVisible();
  await shot(page, '03c-history-one-follower-missed-dark');
  await page.getByRole('combobox', { name: 'Account' }).click();
  await page.getByRole('option', { name: 'All accounts' }).click();

  await page.getByText('Activity', { exact: true }).first().click();
  await shot(page, '04-activity-dark');

  await page.getByText('Copy settings', { exact: true }).first().click();
  await expect(page.getByTestId('follower-5100002')).toBeVisible();
  await shot(page, '05-copy-settings-dark');
  await page.getByRole('combobox', { name: 'Account' }).click();
  await expect(page.getByRole('option').first()).toBeVisible();
  await page.waitForTimeout(250);
  await page.screenshot({ path: `${dir}/05b-account-picker-dark.png` });
  await page.keyboard.press('Escape');

  await page.getByText('Settings', { exact: true }).first().click();
  await shot(page, '06-settings-dark');

  await page.getByRole('button', { name: /switch to light theme/i }).click();
  await page.getByText('Dashboard', { exact: true }).first().click();
  await shot(page, '07-dashboard-light');
  await page.getByText('Positions', { exact: true }).first().click();
  await shot(page, '08-positions-light');
  await page.getByText('History', { exact: true }).first().click();
  await expect(page.getByTestId('latency-chart')).toBeVisible();
  await shot(page, '08a-history-light');
  await page.getByText('Copy settings', { exact: true }).first().click();
  await shot(page, '08b-copy-settings-light');

  await page.getByText('Dashboard', { exact: true }).first().click();
  await page.getByRole('button', { name: 'Stop' }).click();
  await expect(page.getByTestId('copier-state')).toHaveText('Stopped');
  // Stopping clears tracked positions.
  await expect(page.getByText('copier stopped')).toBeVisible();
  await page.getByRole('button', { name: 'Go live…' }).click();
  await expect(page.getByRole('button', { name: 'Start live copying' })).toBeDisabled();
  await page.waitForTimeout(500); // let the modal finish its open animation
  await shot(page, '09-go-live-confirmation-light');

  expect(errors).toEqual([]);
});
