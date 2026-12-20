import { MantineProvider } from '@mantine/core';
import { render } from '@testing-library/react';
import type { ReactElement } from 'react';
import type { Backend } from '../api/backend';
import { CopierProvider } from '../state/CopierContext';
import { DEFAULT_PALETTE_ID, paletteById, paletteResolver } from '../palettes';
import { buildTheme } from '../theme';

const palette = paletteById(DEFAULT_PALETTE_ID);
const theme = buildTheme(palette);

export function renderWithProviders(ui: ReactElement, backend?: Backend) {
  return render(
    <MantineProvider theme={theme} cssVariablesResolver={paletteResolver(palette)} defaultColorScheme="dark">
      {backend ? <CopierProvider backend={backend}>{ui}</CopierProvider> : ui}
    </MantineProvider>,
  );
}
