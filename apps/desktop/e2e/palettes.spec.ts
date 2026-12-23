import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';

const dir = process.env.SCREENSHOT_DIR ?? 'test-results/screens';
const PALETTES = [
  ['cream', 'Cream · Lavender'],
  ['indigo', 'Slate · Indigo'],
  ['blue', 'Slate · Blue'],
  ['iris', 'Mauve · Iris'],
  ['cyan', 'Slate · Cyan'],
] as const;

async function nav(page: Page, label: string) {
  await page.getByText(label, { exact: true }).first().click();
}

/** Lays screenshots out in a 2×2 grid and saves one comparison image. */
async function contactSheet(page: Page, files: string[], titles: string[], out: string, dark: boolean) {
  const cells = files
    .map((f, i) => `<figure><figcaption>${titles[i]}</figcaption><img src="data:image/png;base64,${readFileSync(f).toString('base64')}"></figure>`)
    .join('');
  await page.setViewportSize({ width: 2680, height: 1800 });
  await page.setContent(
    `<style>body{margin:0;padding:24px;background:${dark ? '#000' : '#ddd'};font:600 28px system-ui;color:${dark ? '#fff' : '#111'}}
     main{display:grid;grid-template-columns:1fr 1fr;gap:24px}figure{margin:0}img{width:100%;border-radius:10px;display:block}
     figcaption{margin:0 0 10px 4px}</style><main>${cells}</main>`,
  );
  await page.screenshot({ path: out, fullPage: true });
}

/** Runs the scripted demo for a while, then stops so the primary button shows. */
async function seed(page: Page) {
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.goto('/?stepMs=250');
  const set1 = page.getByTestId('set-5100001');
  await set1.getByRole('button', { name: 'Start dry run' }).click();
  await expect(page.getByText(/master changed #1001/i).first()).toBeVisible({ timeout: 10_000 });
  await set1.getByRole('button', { name: 'Stop' }).click();
  await expect(page.getByTestId('state-5100001')).toHaveText('Stopped');
}

test('palette gallery', async ({ page }) => {
  await seed(page);
  for (const scheme of ['dark', 'light'] as const) {
    if (scheme === 'light') await page.getByRole('button', { name: /switch to light theme/i }).click();
    const files: string[] = [];
    for (const [id] of PALETTES) {
      await nav(page, 'Settings');
      await page.getByTestId(`palette-${id}`).click();
      await nav(page, 'Dashboard');
      await page.evaluate(() => window.scrollTo(0, 0));
      await page.mouse.move(0, 0);
      const file = `${dir}/palette-${id}-${scheme}.png`;
      await page.screenshot({ path: file });
      files.push(file);
    }
    await contactSheet(page, files, PALETTES.map(([, n]) => n), `${dir}/compare-${scheme}.png`, scheme === 'dark');
    await seed(page);
  }
});
