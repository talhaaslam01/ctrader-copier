import { describe, expect, it } from 'vitest';
import boot from '../public/boot.js?raw';
import conf from '../src-tauri/tauri.conf.json';
import { BUTTON, COLORS, contrastRatio, cssVariablesResolver, mix, TUPLES } from './colors';
import { theme } from './theme';

const AA = 4.5;
const vars = cssVariablesResolver(theme as never);

describe('colors meet WCAG AA contrast', () => {
  for (const scheme of ['dark', 'light'] as const) {
    const c = COLORS[scheme];
    const v = vars[scheme] as Record<string, string>;
    it(`${scheme}: body, muted and accent text`, () => {
      for (const surface of [c.card, c.page, c.chrome]) {
        expect(contrastRatio(c.text, surface)).toBeGreaterThanOrEqual(7);
        expect(contrastRatio(c.muted, surface)).toBeGreaterThanOrEqual(AA);
        expect(contrastRatio(c.accentText, surface)).toBeGreaterThanOrEqual(AA);
      }
    });
    it(`${scheme}: buy/sell/warning text, plain and on its tinted badge`, () => {
      for (const name of ['brand', 'green', 'red', 'amber']) {
        const text = v[`--mantine-color-${name}-text`];
        expect(contrastRatio(text, c.card), name).toBeGreaterThanOrEqual(AA);
        const tint = v[`--mantine-color-${name}-light`];
        const mixed = /color-mix\(in srgb, (#\w+) (\d+)%, transparent\)/.exec(tint);
        const badge = mixed ? mix(mixed[1], c.card, Number(mixed[2])) : tint;
        expect(contrastRatio(text, badge), `${name} badge`).toBeGreaterThanOrEqual(4);
      }
    });
    it(`${scheme}: switches and checkboxes stand out when on`, () => {
      // WCAG 1.4.11: 3:1 for controls against what's around them.
      expect(contrastRatio(c.control, c.card)).toBeGreaterThanOrEqual(3);
    });
    it(`${scheme}: text on filled buttons`, () => {
      expect(contrastRatio(BUTTON.text, v['--mantine-primary-color-filled'])).toBeGreaterThanOrEqual(AA);
      expect(contrastRatio(BUTTON.text, v['--mantine-color-red-filled'])).toBeGreaterThanOrEqual(AA);
    });
  }

  it('defines all ten shades for every Mantine color', () => {
    for (const t of Object.values(TUPLES)) {
      expect(t).toHaveLength(10);
      t.forEach((hex) => expect(hex).toMatch(/^#[0-9a-f]{6}$/i));
    }
  });

  it('computes known contrast ratios', () => {
    expect(contrastRatio('#ffffff', '#000000')).toBeCloseTo(21, 1);
    expect(contrastRatio('#777777', '#ffffff')).toBeCloseTo(4.48, 2);
  });
});

it('the window paints the page color before the app loads', () => {
  expect(boot).toContain(`dark: '${COLORS.dark.page}'`);
  expect(boot).toContain(`light: '${COLORS.light.page}'`);
  expect(conf.app.windows[0].backgroundColor).toBe(COLORS.dark.page);
});
