import { ActionIcon, AppShell, Badge, Box, Group, MantineProvider, NavLink, ScrollArea, Stack, Text, Tooltip, useComputedColorScheme } from '@mantine/core';
import { Notifications } from '@mantine/notifications';
import { IconActivity, IconArrowLeft, IconArrowRight, IconChartCandle, IconDownload, IconHistory, IconLayoutDashboard, IconLayoutSidebarLeftCollapse, IconLayoutSidebarLeftExpand, IconSettings, IconUsersGroup } from '@tabler/icons-react';
import { useEffect, useState } from 'react';
import type { Backend } from './api/backend';
import { AlertsListener } from './components/AlertsListener';
import { AppLogo } from './components/AppLogo';
import { ColorSchemeToggle } from './components/ColorSchemeToggle';
import { StatusBadge } from './components/StatusBadge';
import { WindowButtons } from './components/WindowButtons';
import { cssVariablesResolver } from './colors';
import { keepsContextMenu } from './lib/contextMenu';
import { NavContext, usePageHistory, type Page } from './nav';
import { Activity } from './pages/Activity';
import { Dashboard } from './pages/Dashboard';
import { Followers } from './pages/Followers';
import { History } from './pages/History';
import { Positions } from './pages/Positions';
import { Settings } from './pages/Settings';
import { CopierProvider, useCopier } from './state/CopierContext';
import { UpdateProvider, useUpdate } from './state/update';
import { theme } from './theme';

const PAGES: { id: Page; label: string; icon: typeof IconActivity }[] = [
  { id: 'dashboard', label: 'Dashboard', icon: IconLayoutDashboard },
  { id: 'followers', label: 'Copy settings', icon: IconUsersGroup },
  { id: 'positions', label: 'Positions', icon: IconChartCandle },
  { id: 'history', label: 'History', icon: IconHistory },
  { id: 'activity', label: 'Activity', icon: IconActivity },
  { id: 'settings', label: 'Settings', icon: IconSettings },
];

const HEADER = 48;
const SIDEBAR = 236;
/** Collapsed: icons only, at the same place as in the full sidebar. */
const SIDEBAR_COLLAPSED = 68;
const SIDEBAR_KEY = 'copier.sidebar';

/** Whether the sidebar is collapsed; remembered between starts. */
function useSidebar() {
  const [collapsed, setCollapsed] = useState(() => {
    try {
      return window.localStorage.getItem(SIDEBAR_KEY) === 'collapsed';
    } catch {
      return false;
    }
  });
  const toggle = () => {
    setCollapsed(!collapsed);
    try {
      window.localStorage.setItem(SIDEBAR_KEY, collapsed ? 'expanded' : 'collapsed');
    } catch {
      // storage unavailable: not remembered
    }
  };
  return { collapsed, toggle };
}

/** Remembers the theme so boot.js can paint its background before the app loads. */
function BootColors() {
  const scheme = useComputedColorScheme('dark');
  useEffect(() => {
    try {
      window.localStorage.setItem('copier.boot', JSON.stringify({ scheme }));
    } catch {
      // storage unavailable: boot.js falls back to the dark default
    }
  }, [scheme]);
  return null;
}

/** Plays the opening animation (the window was hidden, e.g. in the tray). */
function playOpening() {
  const root = document.getElementById('root');
  if (!root) return;
  root.classList.remove('window-opening');
  void root.offsetWidth; // restart the animation if it is still running
  root.classList.add('window-opening');
}

function Shell() {
  const { page, navigate, back, forward, canGoBack, canGoForward } = usePageHistory('dashboard');
  const { backend, snapshot, goLiveRequest } = useCopier();
  const update = useUpdate();
  const { collapsed, toggle } = useSidebar();
  const toggleLabel = collapsed ? 'Expand sidebar' : 'Collapse sidebar';
  const newVersion = update.result?.updateAvailable ? update.result.latest : null;
  const updateLabel = newVersion && `${update.result?.ready ? 'Restart to update' : update.installing ? 'Updating' : 'Update available'} · v${newVersion.version}`;
  const counts: Partial<Record<Page, number>> = { positions: snapshot.master.length || undefined };

  // Shell has rendered: show the window (it starts hidden). Reopened from the
  // tray, it starts on the dashboard; Back returns to the earlier page.
  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void (async () => {
      const unsubscribe = await backend.onWindowShown(() => {
        navigate('dashboard');
        playOpening();
      });
      if (gone) unsubscribe();
      else stop = unsubscribe;
      await backend.uiReady();
    })();
    return () => {
      gone = true;
      stop?.();
    };
  }, [backend, navigate]);

  // No browser menu (Back, Reload, Print…) on right-click, except where it is useful.
  useEffect(() => {
    const block = (e: MouseEvent) => {
      if (!keepsContextMenu(e)) e.preventDefault();
    };
    document.addEventListener('contextmenu', block);
    return () => document.removeEventListener('contextmenu', block);
  }, []);

  // "Go live…" in the tray: the dashboard's set card asks for confirmation.
  useEffect(() => {
    if (goLiveRequest !== null) navigate('dashboard');
  }, [goLiveRequest, navigate]);

  return (
    <NavContext.Provider value={navigate}>
      <AppShell header={{ height: HEADER }} navbar={{ width: collapsed ? SIDEBAR_COLLAPSED : SIDEBAR, breakpoint: 0 }} padding={0}>
        {/* Also the window's title bar: drag to move, double-click to maximize. Above dialogs, so the window can always be moved and closed. */}
        <AppShell.Header className="title-bar" zIndex={400} data-tauri-drag-region="deep">
          <Group h="100%" pl="xs" justify="space-between" wrap="nowrap">
            <Group gap={10} wrap="nowrap">
              <Group gap={2} wrap="nowrap">
                <ActionIcon variant="subtle" color="gray" aria-label={toggleLabel} title={toggleLabel} aria-expanded={!collapsed} onClick={toggle}>
                  {collapsed ? <IconLayoutSidebarLeftExpand size={18} stroke={1.7} /> : <IconLayoutSidebarLeftCollapse size={18} stroke={1.7} />}
                </ActionIcon>
                <ActionIcon variant="subtle" color="gray" aria-label="Back" title="Back" disabled={!canGoBack} className="nav-arrow" onClick={back}>
                  <IconArrowLeft size={18} stroke={1.7} />
                </ActionIcon>
                <ActionIcon variant="subtle" color="gray" aria-label="Forward" title="Forward" disabled={!canGoForward} className="nav-arrow" onClick={forward}>
                  <IconArrowRight size={18} stroke={1.7} />
                </ActionIcon>
              </Group>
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
            <Group gap="xs" h="100%" wrap="nowrap">
              <StatusBadge />
              <ColorSchemeToggle />
              <WindowButtons controls={backend.window} />
            </Group>
          </Group>
        </AppShell.Header>

        <AppShell.Navbar p="sm" className="nav-bar" data-collapsed={collapsed || undefined}>
          <AppShell.Section grow component={ScrollArea}>
            <Stack gap={2}>
              {PAGES.map((p) => (
                <Tooltip key={p.id} label={counts[p.id] ? `${p.label} (${counts[p.id]})` : p.label} position="right" disabled={!collapsed}>
                  <NavLink
                    label={p.label}
                    aria-label={collapsed ? p.label : undefined}
                    noWrap
                    leftSection={<p.icon size={19} stroke={1.7} />}
                    active={page === p.id}
                    onClick={() => navigate(p.id)}
                    variant="subtle"
                    rightSection={
                      counts[p.id] && !collapsed ? (
                        <Text size="xs" c="dimmed" className="tabular">
                          {counts[p.id]}
                        </Text>
                      ) : null
                    }
                  />
                </Tooltip>
              ))}
            </Stack>
          </AppShell.Section>
          <AppShell.Section>
            {collapsed ? (
              updateLabel && (
                <Tooltip label={updateLabel} position="right">
                  <ActionIcon variant="light" size={43} aria-label={updateLabel} onClick={() => navigate('settings')} data-testid="update-badge">
                    <IconDownload size={19} stroke={1.7} />
                  </ActionIcon>
                </Tooltip>
              )
            ) : (
              <Stack gap={4} px="sm" py="xs" className="nav-footer">
                {updateLabel && (
                  <Badge color="brand" variant="light" style={{ cursor: 'pointer' }} onClick={() => navigate('settings')} data-testid="update-badge">
                    {updateLabel}
                  </Badge>
                )}
                <Text size="xs" c="dimmed">
                  Version {update.current ?? '…'}
                </Text>
              </Stack>
            )}
          </AppShell.Section>
        </AppShell.Navbar>

        <AppShell.Main className="app-main">
          {/* Scrolls below the title bar; a new page starts at the top. */}
          <Box key={page} className="app-scroll" p="xl" data-testid="page-scroll">
            <Box maw={1200} mx="auto">
              {page === 'dashboard' && <Dashboard />}
              {page === 'followers' && <Followers />}
              {page === 'positions' && <Positions />}
              {page === 'history' && <History />}
              {page === 'activity' && <Activity />}
              {page === 'settings' && <Settings />}
            </Box>
          </Box>
        </AppShell.Main>
      </AppShell>
    </NavContext.Provider>
  );
}

export default function App({ backend }: { backend: Backend }) {
  return (
    <MantineProvider theme={theme} cssVariablesResolver={cssVariablesResolver} defaultColorScheme="dark">
      <BootColors />
      <Notifications position="bottom-right" />
      <CopierProvider backend={backend}>
        <UpdateProvider backend={backend}>
          <AlertsListener />
          <Shell />
        </UpdateProvider>
      </CopierProvider>
    </MantineProvider>
  );
}
