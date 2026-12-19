import { Badge, Card, createTheme, type MantineColorsTuple, Paper } from '@mantine/core';

// Neutral, slightly blue-tinted greys for a trading-terminal dark mode.
// Index 0 = lightest (text) … 7 = page background … 9 = darkest.
const dark: MantineColorsTuple = ['#d6dce3', '#b3bcc6', '#8b95a1', '#5f6a77', '#2e3641', '#212833', '#171c24', '#10141a', '#0b0e13', '#07090c'];

export const theme = createTheme({
  primaryColor: 'teal',
  primaryShade: { light: 7, dark: 5 },
  colors: { dark },
  defaultRadius: 'md',
  cursorType: 'pointer',
  fontFamily: 'Inter, "Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, Roboto, sans-serif',
  fontFamilyMonospace: '"JetBrains Mono", "Cascadia Mono", ui-monospace, Menlo, Consolas, monospace',
  headings: { fontWeight: '650' },
  components: {
    Card: Card.extend({ defaultProps: { withBorder: true, radius: 'lg', padding: 'lg' } }),
    Paper: Paper.extend({ defaultProps: { radius: 'lg' } }),
    Badge: Badge.extend({ defaultProps: { variant: 'light', radius: 'sm' } }),
  },
});
