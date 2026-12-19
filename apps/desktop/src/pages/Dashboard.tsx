import { Alert, Anchor, Button, Card, Group, Loader, SimpleGrid, Stack, Text, Title } from '@mantine/core';
import { IconChartCandle, IconClockHour4, IconCopy, IconInfoCircle, IconListCheck, IconRefresh } from '@tabler/icons-react';
import { AccountCard } from '../components/AccountCard';
import { ActivityList } from '../components/ActivityList';
import { CopierControl } from '../components/CopierControl';
import { PageHeader } from '../components/PageHeader';
import { StatCard } from '../components/StatCard';
import { averageLatency } from '../lib/format';
import { useNavigate } from '../nav';
import { useCopier } from '../state/CopierContext';

function Onboarding() {
  const { overview } = useCopier();
  const navigate = useNavigate();
  if (!overview) return null;
  const steps = [
    { done: overview.credentials.source !== 'none', text: 'Enter your cTrader Open API credentials', page: 'settings' as const },
    { done: overview.signedIn, text: 'Sign in with your cTrader ID', page: 'settings' as const },
    { done: !!overview.settings, text: 'Choose the master and follower accounts', page: 'followers' as const },
  ];
  if (steps.every((s) => s.done)) return null;
  return (
    <Alert color="blue" variant="light" icon={<IconInfoCircle />} title="Finish setting up" mb="lg">
      <Stack gap={4}>
        {steps.map((s, i) => (
          <Text key={i} size="sm" td={s.done ? 'line-through' : undefined} c={s.done ? 'dimmed' : undefined}>
            {i + 1}.{' '}
            {s.done ? (
              s.text
            ) : (
              <Anchor component="button" size="sm" onClick={() => navigate(s.page)}>
                {s.text}
              </Anchor>
            )}
          </Text>
        ))}
      </Stack>
    </Alert>
  );
}

export function Dashboard() {
  const { overview, accounts, accountsLoading, accountsError, refreshAccounts, snapshot, activity, status } = useCopier();
  const navigate = useNavigate();
  const settings = overview?.settings ?? null;
  const latency = averageLatency(activity);
  const actions = activity.filter((e) => e.type === 'action').length;
  const copies = snapshot.followers.length;
  const simulated = snapshot.followers.filter((f) => f.simulated).length;

  const role = (login: number | null) =>
    login == null || !settings ? 'unused' : login === settings.master ? 'master' : settings.followers.some((f) => f.login === login) ? 'follower' : 'unused';
  const sorted = [...(accounts ?? [])].sort((a, b) => {
    const order = { master: 0, follower: 1, unused: 2 };
    return order[role(a.login)] - order[role(b.login)];
  });

  return (
    <>
      <PageHeader title="Dashboard" description="Copier status, accounts and what happened recently." />
      <Onboarding />
      <Stack gap="lg">
        <CopierControl />

        <SimpleGrid cols={{ base: 2, md: 4 }}>
          <StatCard label="Master positions" value={snapshot.master.length} icon={<IconChartCandle size={20} />} hint={status.state === 'running' ? 'open now' : 'copier stopped'} />
          <StatCard
            label="Follower copies"
            value={copies}
            icon={<IconCopy size={20} />}
            color="violet"
            hint={simulated > 0 ? `${simulated} simulated (dry run)` : 'open now'}
          />
          <StatCard label="Actions" value={actions} icon={<IconListCheck size={20} />} color="cyan" hint="orders sent or simulated" />
          <StatCard label="Copy latency" value={latency != null ? `${latency} ms` : '—'} icon={<IconClockHour4 size={20} />} color="grape" hint="average, master fill → follower fill" />
        </SimpleGrid>

        <div>
          <Group justify="space-between" mb="sm">
            <Title order={4}>Accounts</Title>
            <Button variant="subtle" size="xs" leftSection={<IconRefresh size={14} />} onClick={refreshAccounts} loading={accountsLoading} disabled={!overview?.signedIn}>
              Refresh
            </Button>
          </Group>
          {accountsError ? (
            <Alert color="red" variant="light">
              {accountsError}
            </Alert>
          ) : accounts === null ? (
            accountsLoading ? (
              <Group justify="center" py="xl">
                <Loader size="sm" />
              </Group>
            ) : (
              <Text c="dimmed" size="sm">
                Sign in to see your accounts.
              </Text>
            )
          ) : (
            <SimpleGrid cols={{ base: 1, sm: 2, lg: 3 }}>
              {sorted.map((a) => (
                <AccountCard key={a.ctidTraderAccountId} account={a} role={role(a.login)} follower={settings?.followers.find((f) => f.login === a.login)} />
              ))}
            </SimpleGrid>
          )}
        </div>

        <Card padding={0}>
          <Group justify="space-between" p="md" pb="xs">
            <Title order={4}>Recent activity</Title>
            <Button variant="subtle" size="xs" onClick={() => navigate('activity')}>
              View all
            </Button>
          </Group>
          <ActivityList entries={activity} limit={8} />
        </Card>
      </Stack>
    </>
  );
}
