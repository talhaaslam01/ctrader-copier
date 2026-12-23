// Color palettes built from Radix Colors 3.0.0 (MIT, https://www.radix-ui.com/colors).
// Each Radix scale has 12 steps with fixed roles: 1 app background, 2 cards,
// 3–5 element backgrounds, 6–8 borders, 9–10 solid fills, 11 muted text,
// 12 strong text. Dark scales are tuned separately, not inverted.
//
// Every palette here was checked for WCAG AA (4.5:1) on body text, muted
// text, accent text and white text on primary buttons — see palettes.test.ts.

import type { CSSVariablesResolver, MantineColorsTuple } from '@mantine/core';

type Scale = readonly [string, string, string, string, string, string, string, string, string, string, string, string];
interface Pair {
  light: Scale;
  dark: Scale;
}

const RADIX = {
  // Warm cream neutrals (light) and a deeper, near-black warm dark — the
  // default "Cream · Lavender" look. Tuned from Radix sand, same 12 roles.
  cream: {
    light: ['#fffdf8', '#f8f4eb', '#f1ece0', '#e9e3d5', '#e1dac9', '#d8d0bd', '#cbc2ad', '#b5ab94', '#8c8474', '#807868', '#615a4e', '#28241d'],
    dark: ['#0b0b0a', '#131312', '#1b1a18', '#232220', '#2a2927', '#343330', '#43423e', '#5c5a55', '#6f6d66', '#7c7b74', '#b5b3ad', '#eeeeec'],
  },
  slate: {
    light: ['#fcfcfd', '#f9f9fb', '#f0f0f3', '#e8e8ec', '#e0e1e6', '#d9d9e0', '#cdced6', '#b9bbc6', '#8b8d98', '#80838d', '#60646c', '#1c2024'],
    dark: ['#111113', '#18191b', '#212225', '#272a2d', '#2e3135', '#363a3f', '#43484e', '#5a6169', '#696e77', '#777b84', '#b0b4ba', '#edeef0'],
  },
  mauve: {
    light: ['#fdfcfd', '#faf9fb', '#f2eff3', '#eae7ec', '#e3dfe6', '#dbd8e0', '#d0cdd7', '#bcbac7', '#8e8c99', '#84828e', '#65636d', '#211f26'],
    dark: ['#121113', '#1a191b', '#232225', '#2b292d', '#323035', '#3c393f', '#49474e', '#625f69', '#6f6d78', '#7c7a85', '#b5b2bc', '#eeeef0'],
  },
  blue: {
    light: ['#fbfdff', '#f4faff', '#e6f4fe', '#d5efff', '#c2e5ff', '#acd8fc', '#8ec8f6', '#5eb1ef', '#0090ff', '#0588f0', '#0d74ce', '#113264'],
    dark: ['#0d1520', '#111927', '#0d2847', '#003362', '#004074', '#104d87', '#205d9e', '#2870bd', '#0090ff', '#3b9eff', '#70b8ff', '#c2e6ff'],
  },
  indigo: {
    light: ['#fdfdfe', '#f7f9ff', '#edf2fe', '#e1e9ff', '#d2deff', '#c1d0ff', '#abbdf9', '#8da4ef', '#3e63dd', '#3358d4', '#3a5bc7', '#1f2d5c'],
    dark: ['#11131f', '#141726', '#182449', '#1d2e62', '#253974', '#304384', '#3a4f97', '#435db1', '#3e63dd', '#5472e4', '#9eb1ff', '#d6e1ff'],
  },
  iris: {
    light: ['#fdfdff', '#f8f8ff', '#f0f1fe', '#e6e7ff', '#dadcff', '#cbcdff', '#b8baf8', '#9b9ef0', '#5b5bd6', '#5151cd', '#5753c6', '#272962'],
    dark: ['#13131e', '#171625', '#202248', '#262a65', '#303374', '#3d3e82', '#4a4a95', '#5958b1', '#5b5bd6', '#6e6ade', '#b1a9ff', '#e0dffe'],
  },
  cyan: {
    light: ['#fafdfe', '#f2fafb', '#def7f9', '#caf1f6', '#b5e9f0', '#9ddde7', '#7dcedc', '#3db9cf', '#00a2c7', '#0797b9', '#107d98', '#0d3c48'],
    dark: ['#0b161a', '#101b20', '#082c36', '#003848', '#004558', '#045468', '#12677e', '#11809c', '#00a2c7', '#23afd0', '#4ccce6', '#b6ecf7'],
  },
  grass: {
    light: ['#fbfefb', '#f5fbf5', '#e9f6e9', '#daf1db', '#c9e8ca', '#b2ddb5', '#94ce9a', '#65ba74', '#46a758', '#3e9b4f', '#2a7e3b', '#203c25'],
    dark: ['#0e1511', '#141a15', '#1b2a1e', '#1d3a24', '#25482d', '#2d5736', '#366740', '#3e7949', '#46a758', '#53b365', '#71d083', '#c2f0c2'],
  },
  red: {
    light: ['#fffcfc', '#fff7f7', '#feebec', '#ffdbdc', '#ffcdce', '#fdbdbe', '#f4a9aa', '#eb8e90', '#e5484d', '#dc3e42', '#ce2c31', '#641723'],
    dark: ['#191111', '#201314', '#3b1219', '#500f1c', '#611623', '#72232d', '#8c333a', '#b54548', '#e5484d', '#ec5d5e', '#ff9592', '#ffd1d9'],
  },
  amber: {
    light: ['#fefdfb', '#fefbe9', '#fff7c2', '#ffee9c', '#fbe577', '#f3d673', '#e9c162', '#e2a336', '#ffc53d', '#ffba18', '#ab6400', '#4f3422'],
    dark: ['#16120c', '#1d180f', '#302008', '#3f2700', '#4d3000', '#5c3d05', '#714f19', '#8f6424', '#ffc53d', '#ffd60a', '#ffca16', '#ffe7b3'],
  },
} as const satisfies Record<string, Pair>;

type Gray = 'cream' | 'slate' | 'mauve';
type Accent = 'blue' | 'indigo' | 'iris' | 'cyan';

export interface Palette {
  id: string;
  name: string;
  description: string;
  gray: Gray;
  accent: Accent;
  /** Radix light-scale step (1-based) used for solid buttons. */
  solidStep: 6 | 7 | 9 | 10 | 11;
  /** Text on solid buttons (default white); dark text for pastel buttons. */
  buttonText?: string;
  /** Card and input background in light mode (default white). */
  lightCard?: string;
}

export const PALETTES: readonly Palette[] = [
  {
    id: 'cream',
    name: 'Cream · Lavender',
    description: 'Creamy warm neutrals and soft pastel lavender; a deep near-black at night.',
    gray: 'cream',
    accent: 'iris',
    solidStep: 6,
    buttonText: '#272962',
    lightCard: '#fffdf8',
  },
  { id: 'indigo', name: 'Slate · Indigo', description: 'Cool greys with a deep indigo accent. Calm and high contrast.', gray: 'slate', accent: 'indigo', solidStep: 9 },
  { id: 'blue', name: 'Slate · Blue', description: 'Cool greys with a classic, brighter blue.', gray: 'slate', accent: 'blue', solidStep: 11 },
  { id: 'iris', name: 'Mauve · Iris', description: 'Slightly warm greys with a violet-blue accent.', gray: 'mauve', accent: 'iris', solidStep: 9 },
  { id: 'cyan', name: 'Slate · Cyan', description: 'Cool greys with a fresh cyan accent, terminal-like.', gray: 'slate', accent: 'cyan', solidStep: 11 },
];

export const DEFAULT_PALETTE_ID = 'cream';

export function paletteById(id: string | null | undefined): Palette {
  return PALETTES.find((p) => p.id === id) ?? PALETTES.find((p) => p.id === DEFAULT_PALETTE_ID)!;
}

/** The colors a palette uses, exposed for swatches and tests. */
export function paletteColors(p: Palette) {
  const n = RADIX[p.gray];
  const a = RADIX[p.accent];
  const solid = a.light[p.solidStep - 1];
  const solidHover = a.light[Math.min(p.solidStep, 10)];
  return {
    dark: { page: n.dark[0], card: n.dark[1], border: n.dark[5], text: n.dark[11], muted: n.dark[10], placeholder: n.dark[9], accentText: a.dark[10] },
    light: { page: n.light[1], card: p.lightCard ?? '#ffffff', border: n.light[5], text: n.light[11], muted: n.light[10], placeholder: n.light[8], accentText: a.light[10] },
    solid,
    solidHover,
    buttonText: p.buttonText ?? '#ffffff',
    strong: strongAccent(p),
  };
}

const tuple = (values: string[]) => values as unknown as MantineColorsTuple;

/**
 * Accent for small "on" states (switches, checkboxes, radios, tab underline).
 * Pastel palettes use a deeper step here: a pastel track next to a white knob
 * reads as disabled.
 */
function strongAccent(p: Palette): string {
  const a = RADIX[p.accent].light;
  return p.buttonText ? a[8] : a[p.solidStep - 1];
}

/** Mantine color tuples (light → dark) for a palette. */
export function paletteTuples(p: Palette): Record<'dark' | 'gray' | 'brand' | 'green' | 'red' | 'amber', MantineColorsTuple> {
  const n = RADIX[p.gray];
  const fromLight = (s: Pair) => tuple([s.light[2], s.light[3], s.light[4], s.light[5], s.light[6], s.light[7], s.light[8], s.light[9], s.light[10], s.light[11]]);
  const d = n.dark;
  const l = n.light;
  return {
    // Mantine dark roles: 0 text, 2 dimmed, 3 placeholder, 4 borders, 5 hover, 6 cards/inputs, 7 page.
    dark: tuple([d[11], d[10], d[10], d[9], d[5], d[3], d[1], d[0], d[0], d[0]]),
    // Mantine light roles: 0 hover, 4 borders, 5 placeholder, 6 dimmed, 9 strongest text.
    gray: tuple([l[2], l[3], l[4], l[4], l[5], l[8], l[10], l[10], l[11], l[11]]),
    brand: fromLight(RADIX[p.accent]),
    green: fromLight(RADIX.grass),
    red: fromLight(RADIX.red),
    amber: fromLight(RADIX.amber),
  };
}

/** Per-scheme CSS variables: Radix roles mapped onto Mantine's variables. */
export function paletteResolver(p: Palette): CSSVariablesResolver {
  const n = RADIX[p.gray];
  const colorVars = (name: string, s: Pair, solidStep: number, scheme: 'light' | 'dark') => {
    const sc = s[scheme];
    const solid = s.light[solidStep - 1];
    const solidHover = s.light[Math.min(solidStep, 10)];
    return {
      [`--mantine-color-${name}-filled`]: solid,
      [`--mantine-color-${name}-filled-hover`]: solidHover,
      [`--mantine-color-${name}-light`]: sc[2],
      [`--mantine-color-${name}-light-hover`]: sc[3],
      [`--mantine-color-${name}-light-color`]: sc[10],
      [`--mantine-color-${name}-outline`]: sc[10],
      [`--mantine-color-${name}-outline-hover`]: sc[2],
      [`--mantine-color-${name}-text`]: sc[10],
    };
  };
  const all = (scheme: 'light' | 'dark') => {
    const accent = RADIX[p.accent];
    const brand = colorVars('brand', accent, p.solidStep, scheme);
    return {
      ...brand,
      ...colorVars('green', RADIX.grass, 11, scheme),
      ...colorVars('red', RADIX.red, 11, scheme),
      ...colorVars('amber', RADIX.amber, 11, scheme),
      '--mantine-primary-color-filled': brand['--mantine-color-brand-filled'],
      '--mantine-primary-color-filled-hover': brand['--mantine-color-brand-filled-hover'],
      '--mantine-primary-color-light': brand['--mantine-color-brand-light'],
      '--mantine-primary-color-light-hover': brand['--mantine-color-brand-light-hover'],
      '--mantine-primary-color-light-color': brand['--mantine-color-brand-light-color'],
      '--mantine-primary-color-contrast': p.buttonText ?? '#ffffff',
      '--app-accent-strong': strongAccent(p),
      '--mantine-color-brand-contrast': p.buttonText ?? '#ffffff',
    };
  };
  return () => ({
    variables: {},
    dark: {
      ...all('dark'),
      '--mantine-color-body': n.dark[0],
      '--mantine-color-text': n.dark[11],
      '--mantine-color-dimmed': n.dark[10],
      '--mantine-color-placeholder': n.dark[9],
      '--mantine-color-default': n.dark[1],
      '--app-card': n.dark[1],
      '--mantine-color-default-hover': n.dark[3],
      '--mantine-color-default-border': n.dark[5],
      '--mantine-color-default-color': n.dark[11],
    },
    light: {
      ...all('light'),
      '--mantine-color-body': n.light[1],
      '--mantine-color-text': n.light[11],
      '--mantine-color-dimmed': n.light[10],
      '--mantine-color-placeholder': n.light[8],
      '--mantine-color-default': p.lightCard ?? '#ffffff',
      '--app-card': p.lightCard ?? '#ffffff',
      '--mantine-color-default-hover': n.light[2],
      '--mantine-color-default-border': n.light[5],
      '--mantine-color-default-color': n.light[11],
    },
  });
}

/** WCAG 2.x contrast ratio between two hex colors. */
export function contrastRatio(a: string, b: string): number {
  const lum = (hex: string) => {
    const [r, g, bl] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}
