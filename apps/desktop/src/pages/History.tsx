import { BarChart } from '@mantine/charts';
import { Alert, Badge, Card, EmptyState, Group, ScrollArea, SegmentedControl, Select, SimpleGrid, Stack, Table, Tabs, Text, Title } from '@mantine/core';
import { IconArrowDownRight, IconArrowUpRight, IconArrowsDiff, IconCash, IconCircleOff, IconClock, IconCopy, IconHistory, IconTrophy } from '@tabler/icons-react';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { errorMessage } from '../api/backend';
import type { CopyRecord, HistoryReport, HistoryStats, Mode, SkipRecord } from '../api/types';
import { PageHeader } from '../components/PageHeader';
import { StatCard } from '../components/StatCard';
import { AccountName, useAccountNames } from '../lib/accounts';
import { formatLots, formatMoney, formatPrice } from '../lib/format';
import { useCopier } from '../state/CopierContext';

type Period = 'today' | '7d' | '30d' | 'all';
const DAY = 86_400_000;

/** The filters chosen on this page, kept while the app is open. */
let remembered: { mode: Mode; follower: string; period: Period } | null = null;

function sinceMs(period: Period, now = Date.now()): number | null {
  switch (period) {
    case 'today': {
      const d = new Date(now);
      d.setHours(0, 0, 0, 0);
      return d.getTime();
    }
    case '7d':
      return now - 7 * DAY;
    case '30d':
      return now - 30 * DAY;
    case 'all':
      return null;
  }
}

function formatDateTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { day: '2-digit', month: 'short', hour: '2-digit', minute: '2-digit', hour12: false });
}

function signedMoney(v: number): string {
  return `${v > 0 ? '+' : ''}${formatMoney(v)}`;
}

const pnlColor = (v: number | null | undefined) => (v == null || Math.abs(v) < 0.005 ? undefined : v > 0 ? 'green' : 'red');
const pips = (v: number | null | undefined) => (v == null ? '—' : `${v > 0 ? '+' : ''}${v.toFixed(1)} pips`);
const ms = (v: number | null | undefined) => (v == null ? '—' : `${v} ms`);

const th = (label: string) => (
  <Table.Th>
    <Text className="eyebrow">{label}</Text>
  </Table.Th>
);

function Side({ side }: { side: CopyRecord['side'] }) {
  const buy = side === 'Buy';
  return (
    <Group gap={2} c={buy ? 'green' : 'red'} wrap="nowrap">
      {buy ? <IconArrowUpRight size={15} stroke={2} /> : <IconArrowDownRight size={15} stroke={2} />}
      <Text size="sm" fw={600} c="inherit">
        {side}
      </Text>
    </Group>
  );
}

function Result({ c }: { c: CopyRecord }) {
  if (c.closedMs == null) {
    const partly = c.closedLots > 0 ? `${formatLots(c.closedLots)} of ${formatLots(c.lots)} closed` : null;
    return (
      <Stack gap={0}>
        <Badge color="brand" variant="light" size="sm">
          Open
        </Badge>
        {partly && (
          <Text size="xs" c="dimmed">
            {partly}
            {c.pnl != null && ` · ${signedMoney(c.pnl)}`}
          </Text>
        )}
      </Stack>
    );
  }
  if (c.pnl != null) {
    return (
      <Text size="sm" fw={600} className="tabular" c={pnlColor(c.pnl)}>
        {signedMoney(c.pnl)}
      </Text>
    );
  }
  return (
    <Text size="sm" c="dimmed">
      {c.note ? c.note.charAt(0).toUpperCase() + c.note.slice(1) : c.mode === 'dryRun' ? 'Closed (simulated)' : 'Closed'}
    </Text>
  );
}

function StatCards({ s, mode }: { s: HistoryStats; mode: Mode }) {
  const decided = s.wins + s.losses;
  const live = mode === 'live';
  return (
    <SimpleGrid cols={{ base: 2, md: 3 }} spacing="md">
      <StatCard
        label="Net P/L"
        icon={<IconCash size={18} />}
        value={
          <Text span inherit c={pnlColor(s.netPnl)} data-testid="stat-net-pnl">
            {s.netPnl == null ? '—' : signedMoney(s.netPnl)}
          </Text>
        }
        hint={live ? 'Realized, after commission and swap' : 'Not known in dry run'}
      />
      <StatCard
        label="Win rate"
        icon={<IconTrophy size={18} />}
        value={decided ? `${Math.round((s.wins / decided) * 100)}%` : '—'}
        hint={`${s.wins} won · ${s.losses} lost`}
      />
      <StatCard label="Copies" icon={<IconCopy size={18} />} value={s.copies} hint={`${s.closed} closed · ${s.open} open`} />
      <StatCard
        label="Slippage"
        icon={<IconArrowsDiff size={18} />}
        value={s.avgSlippagePips == null ? '—' : pips(Math.round(s.avgSlippagePips * 10) / 10)}
        hint={s.maxSlippagePips == null ? (live ? 'Average vs the master’s fill' : 'Measured when copying live') : `Average · worst ${pips(s.maxSlippagePips)}`}
      />
      <StatCard
        label="Copy latency"
        icon={<IconClock size={18} />}
        value={ms(s.latencyMedianMs)}
        hint={s.latencyP95Ms == null ? (live ? 'Master fill → follower fill' : 'Measured when copying live') : `Median · 95% within ${s.latencyP95Ms} ms`}
      />
      <StatCard label="Missed copies" icon={<IconCircleOff size={18} />} value={s.missed} hint="Master trades not copied" />
    </SimpleGrid>
  );
}

function ByFollower({ stats }: { stats: HistoryStats[] }) {
  return (
    <Card padding={0}>
      <Title order={4} p="md" pb="sm">
        By follower
      </Title>
      <Table verticalSpacing={10} style={{ borderTop: '1px solid var(--mantine-color-default-border)' }}>
        <Table.Thead>
          <Table.Tr>
            {th('Follower')}
            {th('Copies')}
            {th('Net P/L')}
            {th('Won / lost')}
            {th('Avg slippage')}
            {th('Latency (median / 95%)')}
            {th('Missed')}
          </Table.Tr>
        </Table.Thead>
        <Table.Tbody>
          {stats.map((s) => (
            <Table.Tr key={s.followerLogin} data-testid={`history-follower-${s.followerLogin}`}>
              <Table.Td pl="md">
                <AccountName login={s.followerLogin} />
              </Table.Td>
              <Cell>{s.copies}</Cell>
              <Cell c={pnlColor(s.netPnl)}>{s.netPnl == null ? '—' : signedMoney(s.netPnl)}</Cell>
              <Cell>
                {s.wins} / {s.losses}
              </Cell>
              <Cell>{s.avgSlippagePips == null ? '—' : pips(Math.round(s.avgSlippagePips * 10) / 10)}</Cell>
              <Cell>{s.latencyMedianMs == null ? '—' : `${s.latencyMedianMs} / ${s.latencyP95Ms} ms`}</Cell>
              <Cell>{s.missed}</Cell>
            </Table.Tr>
          ))}
        </Table.Tbody>
      </Table>
    </Card>
  );
}

function Cell({ children, c }: { children: ReactNode; c?: string }) {
  return (
    <Table.Td>
      <Text size="sm" className="tabular" c={c}>
        {children}
      </Text>
    </Table.Td>
  );
}

/** Latency of the most recent live copies, oldest left. */
function LatencyChart({ copies, median }: { copies: CopyRecord[]; median: number | null }) {
  const data = copies
    .filter((c) => c.latencyMs != null)
    .slice(0, 60)
    .reverse()
    .map((c) => ({ time: formatDateTime(c.openedMs), latency: c.latencyMs!, symbol: c.symbol }));
  if (data.length < 2) return null;
  return (
    <Card data-testid="latency-chart">
      <Group justify="space-between" mb="sm">
        <Stack gap={0}>
          <Title order={4}>Copy latency</Title>
          <Text size="sm" c="dimmed">
            Master fill → follower fill, last {data.length} copies{median != null && ` · median ${median} ms (line)`}
          </Text>
        </Stack>
      </Group>
      <BarChart
        h={200}
        data={data}
        dataKey="time"
        series={[{ name: 'latency', label: 'Latency', color: 'brand.6' }]}
        unit=" ms"
        tickLine="y"
        gridAxis="x"
        withXAxis={false}
        referenceLines={median == null ? [] : [{ y: median, color: 'gray.6' }]}
      />
    </Card>
  );
}

function CopiesTable({ copies }: { copies: CopyRecord[] }) {
  return (
    <ScrollArea.Autosize mah={520}>
      <Table verticalSpacing={10} stickyHeader>
        <Table.Thead>
          <Table.Tr>
            {th('Opened')}
            {th('Follower')}
            {th('Trade')}
            {th('Fill')}
            {th('Slippage')}
            {th('Latency')}
            {th('Result')}
          </Table.Tr>
        </Table.Thead>
        <Table.Tbody>
          {copies.map((c) => (
            <Table.Tr key={c.id} data-testid={`copy-${c.id}`}>
              <Cell>{formatDateTime(c.openedMs)}</Cell>
              <Table.Td>
                <AccountName login={c.followerLogin} />
              </Table.Td>
              <Table.Td>
                <Group gap={8} wrap="nowrap">
                  <Side side={c.side} />
                  <Text size="sm" className="tabular">
                    {formatLots(c.lots)} {c.symbol}
                  </Text>
                </Group>
                <Text size="xs" c="dimmed" className="tabular">
                  copy of master #{c.masterPositionId}
                </Text>
              </Table.Td>
              <Cell>{formatPrice(c.fillPrice)}</Cell>
              <Cell>{pips(c.slippagePips)}</Cell>
              <Cell>{ms(c.latencyMs)}</Cell>
              <Table.Td>
                <Result c={c} />
              </Table.Td>
            </Table.Tr>
          ))}
        </Table.Tbody>
      </Table>
    </ScrollArea.Autosize>
  );
}

function SkipsTable({ skips }: { skips: SkipRecord[] }) {
  return (
    <ScrollArea.Autosize mah={520}>
      <Table verticalSpacing={10} stickyHeader>
        <Table.Thead>
          <Table.Tr>
            {th('Time')}
            {th('Follower')}
            {th('Master trade')}
            {th('Why it was not copied')}
          </Table.Tr>
        </Table.Thead>
        <Table.Tbody>
          {skips.map((s) => (
            <Table.Tr key={s.id} data-testid={`skip-${s.id}`}>
              <Cell>{formatDateTime(s.timeMs)}</Cell>
              <Table.Td>
                <AccountName login={s.followerLogin} />
              </Table.Td>
              <Cell>
                #{s.masterPositionId}
                {s.symbol && ` ${s.symbol}`}
              </Cell>
              <Table.Td>
                <Text size="sm">{s.reason.charAt(0).toUpperCase() + s.reason.slice(1)}</Text>
              </Table.Td>
            </Table.Tr>
          ))}
        </Table.Tbody>
      </Table>
    </ScrollArea.Autosize>
  );
}

export function History() {
  const { backend, status, overview, activity } = useCopier();
  const names = useAccountNames();
  // First visit: the mode the copier runs in; afterwards what was chosen here.
  const [mode, setMode] = useState<Mode>(remembered?.mode ?? (status.state === 'running' && status.mode ? status.mode : 'live'));
  const [follower, setFollower] = useState<string>(remembered?.follower ?? 'all');
  const [period, setPeriod] = useState<Period>(remembered?.period ?? '30d');
  useEffect(() => {
    remembered = { mode, follower, period };
  }, [mode, follower, period]);
  const [report, setReport] = useState<HistoryReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Load at once when a filter changes, and again shortly after new activity
  // (copies and closes are stored as they happen). A newer load wins.
  const latest = useRef(0);
  const load = useCallback(() => {
    const id = ++latest.current;
    backend
      .history({ mode, follower: follower === 'all' ? null : Number(follower), sinceMs: sinceMs(period) })
      .then((r) => {
        if (id === latest.current) {
          setReport(r);
          setError(null);
        }
      })
      .catch((e) => id === latest.current && setError(errorMessage(e)));
  }, [backend, mode, follower, period]);
  useEffect(load, [load]);
  const activityCount = activity.length;
  const seenActivity = useRef(activityCount);
  useEffect(() => {
    if (activityCount === seenActivity.current) return;
    seenActivity.current = activityCount;
    const t = setTimeout(load, 800);
    return () => clearTimeout(t);
  }, [activityCount, load]);

  const followerOptions = useMemo(() => {
    const logins = new Set<number>(overview?.settings?.followers.map((f) => f.login) ?? []);
    report?.followers.forEach((f) => logins.add(f.followerLogin));
    return [{ value: 'all', label: 'All followers' }, ...[...logins].sort((a, b) => a - b).map((l) => ({ value: String(l), label: names.text(l) }))];
  }, [overview, report, names]);

  const empty = report != null && report.copies.length === 0 && report.skips.length === 0;

  return (
    <>
      <PageHeader
        title="Trade history"
        description="Every copy, its result, and the master trades that were not copied. Kept on this computer."
        actions={
          <SegmentedControl
            value={mode}
            onChange={(v) => setMode(v as Mode)}
            data={[
              { value: 'live', label: 'Live' },
              { value: 'dryRun', label: 'Dry run' },
            ]}
            aria-label="Live or dry run"
          />
        }
      />
      <Group mb="lg" gap="md" wrap="wrap">
        <Select data={followerOptions} value={follower} onChange={(v) => setFollower(v ?? 'all')} allowDeselect={false} w={280} aria-label="Follower" />
        <SegmentedControl
          value={period}
          onChange={(v) => setPeriod(v as Period)}
          data={[
            { value: 'today', label: 'Today' },
            { value: '7d', label: '7 days' },
            { value: '30d', label: '30 days' },
            { value: 'all', label: 'All' },
          ]}
          aria-label="Period"
        />
      </Group>

      {error && (
        <Alert color="red" mb="lg" title="Could not load the trade history">
          {error}
        </Alert>
      )}

      {empty ? (
        <Card>
          <EmptyState
            icon={<IconHistory size={36} stroke={1.4} />}
            title={mode === 'live' ? 'No live copies in this period' : 'No dry-run copies in this period'}
            description={
              mode === 'live'
                ? 'Copies appear here once the copier copies live. Simulated copies are under Dry run.'
                : 'Simulated copies appear here while the copier runs in dry run.'
            }
          />
        </Card>
      ) : (
        report && (
          <Stack gap="lg">
            <StatCards s={report.total} mode={mode} />
            {follower === 'all' && report.followers.length > 1 && <ByFollower stats={report.followers} />}
            {mode === 'live' && <LatencyChart copies={report.copies} median={report.total.latencyMedianMs} />}
            <Card padding={0}>
              <Tabs defaultValue="copies">
                <Tabs.List px="md" pt="xs">
                  <Tabs.Tab value="copies">Copies ({report.total.copies})</Tabs.Tab>
                  <Tabs.Tab value="missed">Missed copies ({report.total.missed})</Tabs.Tab>
                </Tabs.List>
                <Tabs.Panel value="copies">
                  {report.copies.length ? (
                    <CopiesTable copies={report.copies} />
                  ) : (
                    <Text c="dimmed" size="sm" p="lg">
                      No copies in this period.
                    </Text>
                  )}
                </Tabs.Panel>
                <Tabs.Panel value="missed">
                  {report.skips.length ? (
                    <SkipsTable skips={report.skips} />
                  ) : (
                    <Text c="dimmed" size="sm" p="lg">
                      Every master trade in this period was copied.
                    </Text>
                  )}
                </Tabs.Panel>
              </Tabs>
            </Card>
          </Stack>
        )
      )}
    </>
  );
}
