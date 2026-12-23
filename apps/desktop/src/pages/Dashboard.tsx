import { Alert, Anchor, Button, Card, Group, SimpleGrid, Stack, Text, Title } from '@mantine/core';
import { IconChartCandle, IconClockHour4, IconCopy, IconListCheck, IconRefresh } from '@tabler/icons-react';
import { AccountCard } from '../components/AccountCard';
import { ActivityList } from '../components/ActivityList';
import { CopierControl } from '../components/CopierControl';
import { InfoNote } from '../components/InfoNote';
import { AccountCardSkeleton, CardSkeleton, StatCardsSkeleton } from '../components/Skeletons';
import { PageHeader } from '../components/PageHeader';
import { StatCard } from '../components/StatCard';
import { accountName } from '../lib/accounts';
import { averageLatency, ftmoResetLocalTime } from '../lib/format';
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
    <InfoNote title="Finish setting up" mb="lg">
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
    </InfoNote>
  );
}

const ROLE_ORDER = { master: 0, follower: 1, unused: 2 } as const;

export function Dashboard() {
  const { loaded, overview, accounts, live, accountsLoading, accountsError, refreshAccounts, snapshot, activity, status } = useCopier();
  const navigate = useNavigate();
  const settings = overview?.settings ?? null;
  const latency = averageLatency(activity);
  const actions = activity.filter((e) => e.type === 'action').length;
  const simulated = snapshot.followers.filter((f) => f.simulated).length;

  const role = (login: number | null): keyof typeof ROLE_ORDER =>
    login == null || !settings ? 'unused' : login === settings.master ? 'master' : settings.followers.some((f) => f.login === login) ? 'follower' : 'unused';
  const sorted = [...(accounts ?? [])].sort((a, b) => ROLE_ORDER[role(a.login)] - ROLE_ORDER[role(b.login)]);

  return (
    <>
      <PageHeader title="Dashboard" description="Copier status, your accounts and recent activity." />
      <Onboarding />
      <Stack gap="xl">
        {loaded ? <CopierControl /> : <CardSkeleton lines={2} />}

        {!loaded ? (
          <StatCardsSkeleton />
        ) : (
          <SimpleGrid cols={{ base: 2, md: 4 }} spacing="md">
            <StatCard label="Master positions" value={snapshot.master.length} icon={<IconChartCandle size={18} stroke={1.7} />} hint={status.state === 'running' ? 'Open now' : 'Copier stopped'} />
            <StatCard
              label="Follower copies"
              value={snapshot.followers.length}
              icon={<IconCopy size={18} stroke={1.7} />}
              hint={simulated > 0 ? `${simulated} simulated in dry run` : 'Open now'}
            />
            <StatCard label="Actions" value={actions} icon={<IconListCheck size={18} stroke={1.7} />} hint="Orders sent or simulated" />
            <StatCard label="Copy latency" value={latency != null ? `${latency} ms` : '—'} icon={<IconClockHour4 size={18} stroke={1.7} />} hint="Master fill → follower fill" />
          </SimpleGrid>
        )}

        <div>
          <Group justify="space-between" mb="sm">
            <Stack gap={0}>
              <Title order={4}>Accounts</Title>
              <Text size="xs" c="dimmed">
                Live balance, today&apos;s P/L and FTMO loss limits. The day resets at {ftmoResetLocalTime()} your time (midnight in Prague, as FTMO counts it).
              </Text>
            </Stack>
            <Button variant="subtle" color="gray" size="xs" leftSection={<IconRefresh size={14} />} onClick={refreshAccounts} loading={accountsLoading} disabled={!overview?.signedIn}>
              Refresh
            </Button>
          </Group>
          {accountsError ? (
            <Alert color="red" variant="light">
              {accountsError}
            </Alert>
          ) : accounts === null ? (
            accountsLoading || !loaded ? (
              <SimpleGrid cols={{ base: 1, md: 2 }} spacing="md">
                <AccountCardSkeleton />
                <AccountCardSkeleton />
              </SimpleGrid>
            ) : (
              <Text c="dimmed" size="sm">
                Sign in to see your accounts.
              </Text>
            )
          ) : (
            <SimpleGrid cols={{ base: 1, md: 2 }} spacing="md">
              {sorted.map((a) => (
                <AccountCard
                  key={a.ctidTraderAccountId}
                  account={a}
                  live={a.login != null ? live[a.login] : undefined}
                  role={role(a.login)}
                  name={accountName(settings, a.login)}
                  follower={settings?.followers.find((f) => f.login === a.login)}
                  guard={status.state === 'running' ? snapshot.risk.find((r) => r.login === a.login) : undefined}
                />
              ))}
            </SimpleGrid>
          )}
        </div>

        <Card padding={0}>
          <Group justify="space-between" px="lg" pt="md" pb="xs">
            <Title order={4}>Recent activity</Title>
            <Button variant="subtle" color="gray" size="xs" onClick={() => navigate('activity')}>
              View all
            </Button>
          </Group>
          <ActivityList entries={activity} limit={8} />
        </Card>
      </Stack>
    </>
  );
}
