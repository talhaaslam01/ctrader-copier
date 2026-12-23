import { Badge, Button, Card, Checkbox, createTheme, NavLink, Paper, Radio, Switch, Table, Tabs, Tooltip } from '@mantine/core';
import { TUPLES } from './colors';

/** The Mantine theme. Colors per scheme come from `cssVariablesResolver`. */
export const theme = createTheme({
  primaryColor: 'brand',
  primaryShade: { light: 6, dark: 6 },
  colors: TUPLES,
  white: '#FFFFFF',
  black: '#1C2024',
  defaultRadius: 'md',
  radius: { xs: '4px', sm: '6px', md: '8px', lg: '12px', xl: '16px' },
  cursorType: 'pointer',
  fontFamily: '"Inter Variable", Inter, "Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, sans-serif',
  fontFamilyMonospace: '"JetBrains Mono", "Cascadia Mono", ui-monospace, Menlo, Consolas, monospace',
  // Larger than Mantine's defaults for comfortable reading: body text is 15px.
  fontSizes: { xs: '0.8125rem', sm: '0.875rem', md: '0.9375rem', lg: '1.0625rem', xl: '1.25rem' },
  lineHeights: { xs: '1.45', sm: '1.5', md: '1.55', lg: '1.55', xl: '1.6' },
  spacing: { xs: '0.625rem', sm: '0.75rem', md: '1rem', lg: '1.25rem', xl: '2rem' },
  headings: {
    fontWeight: '600',
    sizes: {
      h1: { fontSize: '1.875rem', lineHeight: '1.25' },
      h2: { fontSize: '1.5rem', lineHeight: '1.3' },
      h3: { fontSize: '1.1875rem', lineHeight: '1.35' },
      h4: { fontSize: '1.0625rem', lineHeight: '1.4' },
    },
  },
  components: {
    Card: Card.extend({ defaultProps: { withBorder: true, radius: 'lg', padding: 'lg' } }),
    Paper: Paper.extend({ defaultProps: { radius: 'lg' } }),
    Badge: Badge.extend({
      defaultProps: { variant: 'light', radius: 'sm', size: 'md' },
      styles: { root: { textTransform: 'none', fontWeight: 500, letterSpacing: 0, fontSize: 'var(--mantine-font-size-xs)' } },
    }),
    Button: Button.extend({ styles: { root: { fontWeight: 500 } } }),
    NavLink: NavLink.extend({ classNames: { root: 'nav-link' } }),
    Table: Table.extend({ defaultProps: { verticalSpacing: 'sm', horizontalSpacing: 'md' } }),
    Tooltip: Tooltip.extend({ defaultProps: { withArrow: true, openDelay: 250 } }),
    // "On" states: the accent step that stands out in each scheme.
    Switch: Switch.extend({ vars: (_theme, props) => ({ root: props.color ? {} : { '--switch-color': 'var(--app-control)' } }) }),
    Checkbox: Checkbox.extend({ vars: (_theme, props) => ({ root: props.color ? {} : { '--checkbox-color': 'var(--app-control)' } }) }),
    Radio: Radio.extend({ vars: (_theme, props) => ({ root: props.color ? {} : { '--radio-color': 'var(--app-control)' } }) }),
    Tabs: Tabs.extend({ vars: (_theme, props) => ({ root: props.color ? {} : { '--tabs-color': 'var(--app-control)' } }) }),
  },
});
