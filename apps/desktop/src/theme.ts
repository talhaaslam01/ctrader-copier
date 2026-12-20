import { Badge, Button, Card, createTheme, type CSSVariablesResolver, type MantineColorsTuple, NavLink, Paper, Table, Tooltip } from '@mantine/core';

// "Neutral + blue": calm greys, one blue accent, color only where it means something.

// Dark surfaces. 0 = text … 2 = muted … 4 = borders … 6 = cards … 7 = page.
const dark: MantineColorsTuple = ['#E6E8EE', '#C4C9D3', '#8A91A0', '#5C6372', '#1F2430', '#181C25', '#12151C', '#0B0D12', '#08090D', '#050608'];
// Light-mode neutrals.
const gray: MantineColorsTuple = ['#F8F9FB', '#F1F3F6', '#E6E9EE', '#D5DAE1', '#AEB5C0', '#8A91A0', '#5F6675', '#454B57', '#2E333C', '#1A1D23'];
const brand: MantineColorsTuple = ['#EAF2FF', '#D3E3FF', '#A6C5FF', '#78A7FF', '#4C8DFF', '#3A7FFA', '#2B6FEA', '#1F5ECC', '#184EA8', '#113D85'];
const green: MantineColorsTuple = ['#EEFBF3', '#D5F5E1', '#A8EBC3', '#74DFA1', '#3FD07E', '#22C55E', '#17A34A', '#13843D', '#106832', '#0C4F26'];
const red: MantineColorsTuple = ['#FEF2F2', '#FDE3E3', '#FBC5C5', '#F79A9A', '#F26B6B', '#EF4444', '#D92F2F', '#B42424', '#8F1E1E', '#6E1818'];
const amber: MantineColorsTuple = ['#FFF8EB', '#FEEDC9', '#FDDB93', '#FBC65A', '#F8B23A', '#F5A524', '#DA8B12', '#B26F0E', '#8A560E', '#66400C'];

export const theme = createTheme({
  primaryColor: 'brand',
  primaryShade: { light: 6, dark: 4 },
  colors: { dark, gray, brand, green, red, amber },
  white: '#FFFFFF',
  black: '#1A1D23',
  defaultRadius: 'md',
  radius: { xs: '4px', sm: '6px', md: '8px', lg: '12px', xl: '16px' },
  cursorType: 'pointer',
  fontFamily: '"Inter Variable", Inter, "Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, sans-serif',
  fontFamilyMonospace: '"JetBrains Mono", "Cascadia Mono", ui-monospace, Menlo, Consolas, monospace',
  fontSizes: { xs: '0.75rem', sm: '0.8125rem', md: '0.875rem', lg: '1rem', xl: '1.125rem' },
  lineHeights: { xs: '1.4', sm: '1.45', md: '1.5', lg: '1.55', xl: '1.6' },
  headings: {
    fontWeight: '600',
    sizes: {
      h1: { fontSize: '1.75rem', lineHeight: '1.25' },
      h2: { fontSize: '1.375rem', lineHeight: '1.3' },
      h3: { fontSize: '1.125rem', lineHeight: '1.35' },
      h4: { fontSize: '0.9375rem', lineHeight: '1.4' },
    },
  },
  components: {
    Card: Card.extend({ defaultProps: { withBorder: true, radius: 'lg', padding: 'lg' } }),
    Paper: Paper.extend({ defaultProps: { radius: 'lg' } }),
    Badge: Badge.extend({
      defaultProps: { variant: 'light', radius: 'sm', size: 'md' },
      styles: { root: { textTransform: 'none', fontWeight: 500, letterSpacing: 0 } },
    }),
    Button: Button.extend({ styles: { root: { fontWeight: 500 } } }),
    NavLink: NavLink.extend({ classNames: { root: 'nav-link' } }),
    Table: Table.extend({ defaultProps: { verticalSpacing: 'sm', horizontalSpacing: 'md' } }),
    Tooltip: Tooltip.extend({ defaultProps: { withArrow: true, openDelay: 250 } }),
  },
});

/** Light mode: a soft grey page so white cards stand out; matching text colors. */
export const cssVariablesResolver: CSSVariablesResolver = () => ({
  variables: {},
  light: {
    '--mantine-color-body': '#F5F6F8',
    '--mantine-color-text': '#1A1D23',
    '--mantine-color-dimmed': '#5F6675',
    '--mantine-color-default-border': '#E3E6EB',
  },
  dark: {
    '--mantine-color-default-border': '#1F2430',
  },
});
