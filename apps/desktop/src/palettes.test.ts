import { describe, expect, it } from 'vitest';
import { contrastRatio, DEFAULT_PALETTE_ID, PALETTES, paletteById, paletteColors, paletteResolver, paletteTuples } from './palettes';
import { buildTheme } from './theme';

const AA = 4.5;

describe('palettes meet WCAG AA contrast', () => {
  for (const p of PALETTES) {
    describe(p.name, () => {
      const c = paletteColors(p);
      const vars = paletteResolver(p)(buildTheme(p) as never);
      for (const scheme of ['dark', 'light'] as const) {
        const s = c[scheme];
        const v = vars[scheme] as Record<string, string>;
        it(`${scheme}: body, muted and accent text on cards`, () => {
          expect(contrastRatio(s.text, s.card)).toBeGreaterThanOrEqual(7);
          expect(contrastRatio(s.muted, s.card)).toBeGreaterThanOrEqual(AA);
          expect(contrastRatio(s.accentText, s.card)).toBeGreaterThanOrEqual(AA);
          expect(contrastRatio(s.text, s.page)).toBeGreaterThanOrEqual(7);
        });
        it(`${scheme}: buy/sell/warning text is readable`, () => {
          for (const name of ['green', 'red', 'amber']) {
            expect(contrastRatio(v[`--mantine-color-${name}-text`], s.card), name).toBeGreaterThanOrEqual(AA);
          }
        });
        it(`${scheme}: switches and checkboxes stand out when on`, () => {
          // WCAG 1.4.11: 3:1 for controls against what's around them.
          expect(contrastRatio(c.strong, s.card)).toBeGreaterThanOrEqual(3);
          expect(v['--app-accent-strong']).toBe(c.strong);
        });
        it(`${scheme}: text on filled buttons`, () => {
          expect(contrastRatio(c.buttonText, v['--mantine-primary-color-filled'])).toBeGreaterThanOrEqual(AA);
          expect(v['--mantine-primary-color-contrast']).toBe(c.buttonText);
          expect(contrastRatio('#ffffff', v['--mantine-color-red-filled'])).toBeGreaterThanOrEqual(AA);
        });
      }
      it('defines all ten shades for every Mantine color', () => {
        for (const t of Object.values(paletteTuples(p))) {
          expect(t).toHaveLength(10);
          t.forEach((hex) => expect(hex).toMatch(/^#[0-9a-f]{6}$/i));
        }
      });
    });
  }

  it('falls back to the default palette for unknown ids', () => {
    expect(paletteById('nope').id).toBe(DEFAULT_PALETTE_ID);
    expect(paletteById(null).id).toBe(DEFAULT_PALETTE_ID);
  });

  it('computes known contrast ratios', () => {
    expect(contrastRatio('#ffffff', '#000000')).toBeCloseTo(21, 1);
    expect(contrastRatio('#777777', '#ffffff')).toBeCloseTo(4.48, 2);
  });
});
