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
import { cssVariablesResolver, theme } from './theme';

const PAGES: { id: Page; label: string; icon: typeof IconActivity }[] = [
  { id: 'dashboard', label: 'Dashboard', icon: IconLayoutDashboard },
  { id: 'followers', label: 'Copy settings', icon: IconUsersGroup },
  { id: 'positions', label: 'Positions', icon: IconChartCandle },
  { id: 'activity', label: 'Activity', icon: IconActivity },
  { id: 'settings', label: 'Settings', icon: IconSettings },
];

function Shell() {
  const [page, setPage] = useState<Page>('dashboard');
  const { backend, snapshot } = useCopier();
  const counts: Partial<Record<Page, number>> = { positions: snapshot.master.length || undefined };

  return (
    <NavContext.Provider value={setPage}>
      <AppShell header={{ height: 52 }} navbar={{ width: 220, breakpoint: 0 }} padding="xl">
        <AppShell.Header>
          <Group h="100%" px="md" justify="space-between" wrap="nowrap">
            <Group gap={10} wrap="nowrap">
              <AppLogo size={24} />
              <Text fw={600} size="md">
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
                  leftSection={<p.icon size={18} stroke={1.7} />}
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
            <Text size="xs" c="dimmed" px="sm" py="xs">
              Version 0.1.0
            </Text>
          </AppShell.Section>
        </AppShell.Navbar>

        <AppShell.Main>
          <Box maw={1200} mx="auto">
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
    <MantineProvider theme={theme} cssVariablesResolver={cssVariablesResolver} defaultColorScheme="dark">
      <Notifications position="bottom-right" />
      <CopierProvider backend={backend}>
        <Shell />
      </CopierProvider>
    </MantineProvider>
  );
}
