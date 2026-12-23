// The app's colors: cool greys with an indigo accent.
//
// Light scales are Radix Colors 3.0.0 (MIT, https://www.radix-ui.com/colors).
// Each scale has 12 steps with fixed roles: 1 app background, 2 cards, 3–5
// element backgrounds, 6–8 borders, 9–10 solid fills, 11 muted text, 12 strong
// text. The dark greys are lighter than Radix's near-black slate: a dark grey
// in the range of GitHub's "dark dimmed" theme (page #212830, cards #262c36),
// less blue.
//
// Checked for WCAG AA in colors.test.ts: 4.5:1 on body text, muted text,
// accent text and text on filled buttons, 3:1 on controls.

import type { CSSVariablesResolver, MantineColorsTuple } from '@mantine/core';

type Scale = readonly [string, string, string, string, string, string, string, string, string, string, string, string];
interface Pair {
  light: Scale;
  dark: Scale;
}
export type Scheme = 'light' | 'dark';

const SLATE: Pair = {
  light: ['#fcfcfd', '#f9f9fb', '#f0f0f3', '#e8e8ec', '#e0e1e6', '#d9d9e0', '#cdced6', '#b9bbc6', '#8b8d98', '#80838d', '#60646c', '#1c2024'],
  dark: ['#1f2125', '#27292e', '#2e3137', '#34373e', '#3b3f47', '#40444d', '#4d525c', '#626874', '#777d89', '#8f95a1', '#b5bac3', '#eef0f3'],
};
const INDIGO: Pair = {
  light: ['#fdfdfe', '#f7f9ff', '#edf2fe', '#e1e9ff', '#d2deff', '#c1d0ff', '#abbdf9', '#8da4ef', '#3e63dd', '#3358d4', '#3a5bc7', '#1f2d5c'],
  dark: ['#11131f', '#141726', '#182449', '#1d2e62', '#253974', '#304384', '#3a4f97', '#435db1', '#3e63dd', '#5472e4', '#9eb1ff', '#d6e1ff'],
};
const GRASS: Pair = {
  light: ['#fbfefb', '#f5fbf5', '#e9f6e9', '#daf1db', '#c9e8ca', '#b2ddb5', '#94ce9a', '#65ba74', '#46a758', '#3e9b4f', '#2a7e3b', '#203c25'],
  dark: ['#0e1511', '#141a15', '#1b2a1e', '#1d3a24', '#25482d', '#2d5736', '#366740', '#3e7949', '#46a758', '#53b365', '#71d083', '#c2f0c2'],
};
const RED: Pair = {
  light: ['#fffcfc', '#fff7f7', '#feebec', '#ffdbdc', '#ffcdce', '#fdbdbe', '#f4a9aa', '#eb8e90', '#e5484d', '#dc3e42', '#ce2c31', '#641723'],
  dark: ['#191111', '#201314', '#3b1219', '#500f1c', '#611623', '#72232d', '#8c333a', '#b54548', '#e5484d', '#ec5d5e', '#ff9592', '#ffd1d9'],
};
const AMBER: Pair = {
  light: ['#fefdfb', '#fefbe9', '#fff7c2', '#ffee9c', '#fbe577', '#f3d673', '#e9c162', '#e2a336', '#ffc53d', '#ffba18', '#ab6400', '#4f3422'],
  dark: ['#16120c', '#1d180f', '#302008', '#3f2700', '#4d3000', '#5c3d05', '#714f19', '#8f6424', '#ffc53d', '#ffd60a', '#ffca16', '#ffe7b3'],
};

/** Named colors per scheme (light mode has white cards on a light grey page). */
export const COLORS = {
  light: {
    page: SLATE.light[1],
    card: '#ffffff',
    /** Title bar and navigation. */
    chrome: SLATE.light[2],
    border: SLATE.light[5],
    hover: SLATE.light[2],
    /** Selected or hovered item on the title bar and navigation. */
    chromeHover: SLATE.light[4],
    text: SLATE.light[11],
    muted: SLATE.light[10],
    placeholder: SLATE.light[8],
    accentText: INDIGO.light[10],
    /** Switches, checkboxes, tab underline. */
    control: INDIGO.light[8],
    scrollbar: SLATE.light[7],
    scrollbarHover: SLATE.light[8],
  },
  dark: {
    page: SLATE.dark[0],
    card: SLATE.dark[1],
    chrome: '#191b1e',
    border: SLATE.dark[5],
    hover: SLATE.dark[3],
    chromeHover: SLATE.dark[2],
    text: SLATE.dark[11],
    muted: SLATE.dark[10],
    placeholder: SLATE.dark[9],
    accentText: INDIGO.dark[10],
    control: INDIGO.dark[9],
    scrollbar: SLATE.dark[6],
    scrollbarHover: SLATE.dark[7],
  },
} as const;

/** Filled primary button. */
export const BUTTON = { fill: INDIGO.light[8], hover: INDIGO.light[9], text: '#ffffff' } as const;

const tuple = (values: string[]) => values as unknown as MantineColorsTuple;
const fromLight = (s: Pair) => tuple([...s.light.slice(2, 12)]);

/** Mantine color tuples (light → dark). */
export const TUPLES: Record<'dark' | 'gray' | 'brand' | 'green' | 'red' | 'amber', MantineColorsTuple> = (() => {
  const d = SLATE.dark;
  const l = SLATE.light;
  return {
    // Mantine dark roles: 0 text, 2 dimmed, 3 placeholder, 4 borders, 5 hover, 6 cards/inputs, 7 page.
    dark: tuple([d[11], d[10], d[10], d[9], d[5], d[3], d[1], d[0], d[0], d[0]]),
    // Mantine light roles: 0 hover, 4 borders, 5 placeholder, 6 dimmed, 9 strongest text.
    gray: tuple([l[2], l[3], l[4], l[4], l[5], l[8], l[10], l[10], l[11], l[11]]),
    brand: fromLight(INDIGO),
    green: fromLight(GRASS),
    red: fromLight(RED),
    amber: fromLight(AMBER),
  };
})();

function colorVars(name: string, s: Pair, solidStep: number, scheme: Scheme): Record<string, string> {
  const text = s[scheme][10];
  // Tints: Radix's dark ones are made for a near-black page and look like
  // holes on grey, so dark mode mixes the color into whatever is behind it.
  const tint = (step: number, percent: number) => (scheme === 'light' ? s.light[step] : `color-mix(in srgb, ${s.dark[8]} ${percent}%, transparent)`);
  return {
    [`--mantine-color-${name}-filled`]: s.light[solidStep - 1],
    [`--mantine-color-${name}-filled-hover`]: s.light[Math.min(solidStep, 10)],
    [`--mantine-color-${name}-light`]: tint(2, 16),
    [`--mantine-color-${name}-light-hover`]: tint(3, 24),
    [`--mantine-color-${name}-light-color`]: text,
    [`--mantine-color-${name}-outline`]: text,
    [`--mantine-color-${name}-outline-hover`]: tint(2, 12),
    [`--mantine-color-${name}-text`]: text,
  };
}

function schemeVars(scheme: Scheme): Record<string, string> {
  const c = COLORS[scheme];
  const brand = colorVars('brand', INDIGO, 9, scheme);
  return {
    ...brand,
    ...colorVars('green', GRASS, 11, scheme),
    ...colorVars('red', RED, 11, scheme),
    ...colorVars('amber', AMBER, 11, scheme),
    '--mantine-primary-color-filled': brand['--mantine-color-brand-filled'],
    '--mantine-primary-color-filled-hover': brand['--mantine-color-brand-filled-hover'],
    '--mantine-primary-color-light': brand['--mantine-color-brand-light'],
    '--mantine-primary-color-light-hover': brand['--mantine-color-brand-light-hover'],
    '--mantine-primary-color-light-color': brand['--mantine-color-brand-light-color'],
    '--mantine-color-body': c.page,
    '--mantine-color-text': c.text,
    '--mantine-color-dimmed': c.muted,
    '--mantine-color-placeholder': c.placeholder,
    '--mantine-color-default': c.card,
    '--mantine-color-default-hover': c.hover,
    '--mantine-color-default-border': c.border,
    '--mantine-color-default-color': c.text,
    '--app-card': c.card,
    '--app-chrome': c.chrome,
    '--app-chrome-hover': c.chromeHover,
    // Neutral badges.
    '--mantine-color-gray-light': SLATE[scheme][3],
    '--mantine-color-gray-light-hover': c.border,
    '--mantine-color-gray-light-color': c.text,
    '--app-control': c.control,
    '--app-scrollbar': c.scrollbar,
    '--app-scrollbar-hover': c.scrollbarHover,
  };
}

/** Per-scheme CSS variables: the roles above mapped onto Mantine's variables. */
export const cssVariablesResolver: CSSVariablesResolver = () => ({ variables: {}, dark: schemeVars('dark'), light: schemeVars('light') });

/** WCAG 2.x contrast ratio between two hex colors. */
export function contrastRatio(a: string, b: string): number {
  const lum = (hex: string) => {
    const [r, g, bl] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/** `percent` of `color` over `base`, as `color-mix(in srgb, …)` paints it. */
export function mix(color: string, base: string, percent: number): string {
  const ch = (hex: string, i: number) => parseInt(hex.slice(i, i + 2), 16);
  return `#${[1, 3, 5].map((i) => Math.round((ch(color, i) * percent + ch(base, i) * (100 - percent)) / 100).toString(16).padStart(2, '0')).join('')}`;
}
