import { AppShell, Badge, Box, Group, MantineProvider, NavLink, ScrollArea, Stack, Text, useComputedColorScheme } from '@mantine/core';
import { Notifications } from '@mantine/notifications';
import { IconActivity, IconChartCandle, IconHistory, IconLayoutDashboard, IconSettings, IconUsersGroup } from '@tabler/icons-react';
import { useEffect, useMemo, useState } from 'react';
import type { Backend } from './api/backend';
import { AlertsListener } from './components/AlertsListener';
import { AppLogo } from './components/AppLogo';
import { ColorSchemeToggle } from './components/ColorSchemeToggle';
import { StatusBadge } from './components/StatusBadge';
import { NavContext, type Page } from './nav';
import { Activity } from './pages/Activity';
import { Dashboard } from './pages/Dashboard';
import { Followers } from './pages/Followers';
import { History } from './pages/History';
import { Positions } from './pages/Positions';
import { Settings } from './pages/Settings';
import { CopierProvider, useCopier } from './state/CopierContext';
import { paletteColors, paletteResolver } from './palettes';
import { PaletteProvider, usePalette, usePaletteState } from './state/palette';
import { UpdateProvider, useUpdate } from './state/update';
import { buildTheme } from './theme';

const PAGES: { id: Page; label: string; icon: typeof IconActivity }[] = [
  { id: 'dashboard', label: 'Dashboard', icon: IconLayoutDashboard },
  { id: 'followers', label: 'Copy settings', icon: IconUsersGroup },
  { id: 'positions', label: 'Positions', icon: IconChartCandle },
  { id: 'history', label: 'History', icon: IconHistory },
  { id: 'activity', label: 'Activity', icon: IconActivity },
  { id: 'settings', label: 'Settings', icon: IconSettings },
];

/** Remembers the page background so boot.js can paint it before the app loads (no white flash). */
function BootColors() {
  const scheme = useComputedColorScheme('dark');
  const { palette } = usePalette();
  useEffect(() => {
    try {
      window.localStorage.setItem('copier.boot', JSON.stringify({ scheme, bg: paletteColors(palette)[scheme].page }));
    } catch {
      // storage unavailable: boot.js falls back to the dark default
    }
  }, [scheme, palette]);
  return null;
}

function Shell() {
  const [page, setPage] = useState<Page>('dashboard');
  const { backend, snapshot } = useCopier();
  const update = useUpdate();
  const counts: Partial<Record<Page, number>> = { positions: snapshot.master.length || undefined };

  return (
    <NavContext.Provider value={setPage}>
      <AppShell header={{ height: 56 }} navbar={{ width: 236, breakpoint: 0 }} padding="xl">
        <AppShell.Header>
          <Group h="100%" px="md" justify="space-between" wrap="nowrap">
            <Group gap={10} wrap="nowrap">
              <AppLogo size={26} />
              <Text fw={600} size="lg">
                cTrader Copier
              </Text>
              {backend.isDemo && (
                <Badge color="gray" variant="outline" size="sm" title="Running in a browser with sample data; nothing connects to cTrader">
                  Demo data
                </Badge>
              )}
            </Group>
            <Group gap="xs" wrap="nowrap">
              <StatusBadge />
              <ColorSchemeToggle />
            </Group>
          </Group>
        </AppShell.Header>

        <AppShell.Navbar p="sm">
          <AppShell.Section grow component={ScrollArea}>
            <Stack gap={2}>
              {PAGES.map((p) => (
                <NavLink
                  key={p.id}
                  label={p.label}
                  leftSection={<p.icon size={19} stroke={1.7} />}
                  active={page === p.id}
                  onClick={() => setPage(p.id)}
                  variant="subtle"
                  rightSection={
                    counts[p.id] ? (
                      <Text size="xs" c="dimmed" className="tabular">
                        {counts[p.id]}
                      </Text>
                    ) : null
                  }
                />
              ))}
            </Stack>
          </AppShell.Section>
          <AppShell.Section>
            <Stack gap={4} px="sm" py="xs">
              {update.result?.updateAvailable && update.result.latest && (
                <Badge color="brand" variant="light" style={{ cursor: 'pointer' }} onClick={() => setPage('settings')} data-testid="update-badge">
                  Update available · v{update.result.latest.version}
                </Badge>
              )}
              <Text size="xs" c="dimmed">
                Version {update.current ?? '…'}
              </Text>
            </Stack>
          </AppShell.Section>
        </AppShell.Navbar>

        <AppShell.Main>
          <Box maw={1200} mx="auto">
            {page === 'dashboard' && <Dashboard />}
            {page === 'followers' && <Followers />}
            {page === 'positions' && <Positions />}
            {page === 'history' && <History />}
            {page === 'activity' && <Activity />}
            {page === 'settings' && <Settings />}
          </Box>
        </AppShell.Main>
      </AppShell>
    </NavContext.Provider>
  );
}

export default function App({ backend }: { backend: Backend }) {
  const paletteState = usePaletteState();
  const { palette } = paletteState;
  const theme = useMemo(() => buildTheme(palette), [palette]);
  const resolver = useMemo(() => paletteResolver(palette), [palette]);
  return (
    <PaletteProvider value={paletteState}>
      <MantineProvider theme={theme} cssVariablesResolver={resolver} defaultColorScheme="dark">
        <BootColors />
        <Notifications position="bottom-right" />
        <CopierProvider backend={backend}>
          <UpdateProvider backend={backend}>
            <AlertsListener />
            <Shell />
          </UpdateProvider>
        </CopierProvider>
      </MantineProvider>
    </PaletteProvider>
  );
}
