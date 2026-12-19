import { AppShell, Badge, Box, Group, MantineProvider, NavLink, ScrollArea, Stack, Text } from '@mantine/core';
import { Notifications } from '@mantine/notifications';
import { IconActivity, IconChartCandle, IconLayoutDashboard, IconSettings, IconUsersGroup } from '@tabler/icons-react';
import { useState } from 'react';
import type { Backend } from './api/backend';
import { AppLogo } from './components/AppLogo';
import { ColorSchemeToggle } from './components/ColorSchemeToggle';
import { StatusBadge } from './components/StatusBadge';
import { NavContext, type Page } from './nav';
import { Activity } from './pages/Activity';
import { Dashboard } from './pages/Dashboard';
import { Followers } from './pages/Followers';
import { Positions } from './pages/Positions';
import { Settings } from './pages/Settings';
import { CopierProvider, useCopier } from './state/CopierContext';
import { theme } from './theme';

const PAGES: { id: Page; label: string; icon: typeof IconActivity }[] = [
  { id: 'dashboard', label: 'Dashboard', icon: IconLayoutDashboard },
  { id: 'followers', label: 'Copy settings', icon: IconUsersGroup },
  { id: 'positions', label: 'Positions', icon: IconChartCandle },
  { id: 'activity', label: 'Activity', icon: IconActivity },
  { id: 'settings', label: 'Settings', icon: IconSettings },
];

function Shell() {
  const [page, setPage] = useState<Page>('dashboard');
  const { backend, snapshot, activity } = useCopier();
  const counts: Partial<Record<Page, number>> = { positions: snapshot.master.length || undefined };

  return (
    <NavContext.Provider value={setPage}>
      <AppShell header={{ height: 58 }} navbar={{ width: 236, breakpoint: 0 }} padding="lg">
        <AppShell.Header>
          <Group h="100%" px="lg" justify="space-between" wrap="nowrap">
            <Group gap="sm" wrap="nowrap">
              <AppLogo size={30} />
              <Text fw={700} size="lg">
                cTrader Copier
              </Text>
              {backend.isDemo && (
                <Badge color="yellow" variant="outline" size="sm" title="Running in a browser with sample data; nothing connects to cTrader">
                  Demo data
                </Badge>
              )}
            </Group>
            <Group gap="sm" wrap="nowrap">
              <StatusBadge />
              <ColorSchemeToggle />
            </Group>
          </Group>
        </AppShell.Header>

        <AppShell.Navbar p="sm">
          <AppShell.Section grow component={ScrollArea}>
            <Stack gap={4}>
              {PAGES.map((p) => (
                <NavLink
                  key={p.id}
                  label={p.label}
                  leftSection={<p.icon size={19} stroke={1.6} />}
                  active={page === p.id}
                  onClick={() => setPage(p.id)}
                  variant="light"
                  style={{ borderRadius: 'var(--mantine-radius-md)' }}
                  rightSection={
                    counts[p.id] ? (
                      <Badge size="sm" circle>
                        {counts[p.id]}
                      </Badge>
                    ) : null
                  }
                />
              ))}
            </Stack>
          </AppShell.Section>
          <AppShell.Section>
            <Box px="sm" py="xs">
              <Text size="xs" c="dimmed">
                {activity.length} activity entries
              </Text>
              <Text size="xs" c="dimmed">
                v0.1.0
              </Text>
            </Box>
          </AppShell.Section>
        </AppShell.Navbar>

        <AppShell.Main>
          <Box maw={1280} mx="auto">
            {page === 'dashboard' && <Dashboard />}
            {page === 'followers' && <Followers />}
            {page === 'positions' && <Positions />}
            {page === 'activity' && <Activity />}
            {page === 'settings' && <Settings />}
          </Box>
        </AppShell.Main>
      </AppShell>
    </NavContext.Provider>
  );
}

export default function App({ backend }: { backend: Backend }) {
  return (
    <MantineProvider theme={theme} defaultColorScheme="dark">
      <Notifications position="bottom-right" />
      <CopierProvider backend={backend}>
        <Shell />
      </CopierProvider>
    </MantineProvider>
  );
}
