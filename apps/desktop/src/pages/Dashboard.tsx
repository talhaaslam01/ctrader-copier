import { Alert, Anchor, Button, Card, Group, SimpleGrid, Stack, Text, Title } from '@mantine/core';
import { IconChartCandle, IconClockHour4, IconCopy, IconListCheck, IconRefresh } from '@tabler/icons-react';
import { AccountCard } from '../components/AccountCard';
import { ActivityList } from '../components/ActivityList';
import { CopierControl } from '../components/CopierControl';
import { InfoNote } from '../components/InfoNote';
import { AccountCardSkeleton, CardSkeleton, StatCardsSkeleton } from '../components/Skeletons';
import { PageHeader } from '../components/PageHeader';
import { StatCard } from '../components/StatCard';
import type { AccountSummary } from '../api/types';
import { accountName } from '../lib/accounts';
import { averageLatency, ftmoResetLocalTime } from '../lib/format';
import { roleOf, setLabel } from '../lib/sets';
import { useNavigate } from '../nav';
import { useCopier } from '../state/CopierContext';

function Onboarding() {
  const { overview } = useCopier();
  const navigate = useNavigate();
  if (!overview) return null;
  const steps = [
    { done: overview.credentials.source !== 'none', text: 'Enter your cTrader Open API credentials', page: 'settings' as const },
    { done: overview.signedIn, text: 'Sign in with your cTrader ID', page: 'settings' as const },
    { done: !!overview.settings?.sets.length, text: 'Set up a master and its followers', page: 'followers' as const },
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

export function Dashboard() {
  const { loaded, overview, accounts, live, accountsLoading, accountsError, refreshAccounts, snapshot, activity, summary, statusOf, snapshotOf } = useCopier();
  const navigate = useNavigate();
  const settings = overview?.settings ?? null;
  const sets = settings?.sets ?? [];
  const latency = averageLatency(activity);
  const actions = activity.filter((e) => e.type === 'action').length;
  const simulated = snapshot.followers.filter((f) => f.simulated).length;

  const byLogin = new Map((accounts ?? []).filter((a) => a.login != null).map((a) => [a.login!, a]));
  // Accounts grouped by set (master first), then the ones not in any set.
  const groups: { key: string; title: string | null; accounts: AccountSummary[] }[] = sets.map((set) => ({
    key: String(set.master),
    title: setLabel(settings, set),
    accounts: [set.master, ...set.followers.map((f) => f.login)].flatMap((l) => byLogin.get(l) ?? []),
  }));
  const others = (accounts ?? []).filter((a) => roleOf(settings, a.login) === 'unused');
  if (others.length) groups.push({ key: 'others', title: sets.length ? 'Not in a copy set' : null, accounts: others });

  const card = (a: AccountSummary) => {
    const set = sets.find((s) => s.master === a.login || s.followers.some((f) => f.login === a.login));
    const running = set ? statusOf(set.master).state === 'running' : false;
    return (
      <AccountCard
        key={a.ctidTraderAccountId}
        account={a}
        live={a.login != null ? live[a.login] : undefined}
        role={roleOf(settings, a.login)}
        name={accountName(settings, a.login)}
        follower={set?.followers.find((f) => f.login === a.login)}
        guard={running && set ? snapshotOf(set.master).risk.find((r) => r.login === a.login) : undefined}
      />
    );
  };

  return (
    <>
      <PageHeader title="Dashboard" description="Copier status, your accounts and recent activity." />
      <Onboarding />
      <Stack gap="xl">
        {!loaded ? (
          <CardSkeleton lines={2} />
        ) : sets.length ? (
          <Stack gap="sm">
            {sets.map((set) => (
              <CopierControl key={set.master} set={set} />
            ))}
          </Stack>
        ) : null}

        {!loaded ? (
          <StatCardsSkeleton />
        ) : (
          <SimpleGrid cols={{ base: 2, md: 4 }} spacing="md">
            <StatCard label="Master positions" value={snapshot.master.length} icon={<IconChartCandle size={18} stroke={1.7} />} hint={summary.running ? 'Open now, all sets' : 'No set running'} />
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
                Live balance, today&apos;s realized P/L and FTMO loss limits. The day resets at {ftmoResetLocalTime()} your time (midnight in Prague, as FTMO counts it).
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
            <Stack gap="lg">
              {groups.map((g) => (
                <div key={g.key} data-testid={`account-group-${g.key}`}>
                  {g.title && groups.length > 1 && (
                    <Text size="sm" fw={600} c="dimmed" mb={6}>
                      {g.title}
                    </Text>
                  )}
                  <SimpleGrid cols={{ base: 1, md: 2 }} spacing="md">
                    {g.accounts.map(card)}
                  </SimpleGrid>
                </div>
              ))}
            </Stack>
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
