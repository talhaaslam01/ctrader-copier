import { MantineProvider } from '@mantine/core';
import { render } from '@testing-library/react';
import type { ReactElement } from 'react';
import type { Backend } from '../api/backend';
import { CopierProvider } from '../state/CopierContext';
import { cssVariablesResolver } from '../colors';
import { theme } from '../theme';

export function renderWithProviders(ui: ReactElement, backend?: Backend) {
  return render(
    <MantineProvider theme={theme} cssVariablesResolver={cssVariablesResolver} defaultColorScheme="dark">
      {backend ? <CopierProvider backend={backend}>{ui}</CopierProvider> : ui}
    </MantineProvider>,
  );
}
