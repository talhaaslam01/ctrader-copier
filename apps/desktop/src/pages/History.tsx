import { BarChart } from '@mantine/charts';
import { Alert, Badge, Card, EmptyState, Group, ScrollArea, SegmentedControl, Select, SimpleGrid, Stack, Table, Tabs, Text, Title } from '@mantine/core';
import { IconArrowDownRight, IconArrowUpRight, IconArrowsDiff, IconCash, IconCircleOff, IconClock, IconHistory, IconListNumbers, IconTrophy } from '@tabler/icons-react';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { errorMessage } from '../api/backend';
import type { AccountHistory, HistoryPeriod, LatencyPoint, SkipRecord, TradeHistory, TradeRow } from '../api/types';
import { PageHeader } from '../components/PageHeader';
import { StatCardsSkeleton, TableSkeleton } from '../components/Skeletons';
import { StatCard } from '../components/StatCard';
import { AccountName, useAccountNames } from '../lib/accounts';
import { formatLots, formatMoney, formatMove, formatPrice, ftmoResetLocalTime } from '../lib/format';
import { setLabel } from '../lib/sets';
import { useCopier } from '../state/CopierContext';

/** The filters chosen on this page, kept while the app is open. */
let remembered: { account: string; period: HistoryPeriod } | null = null;

function formatDateTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { day: '2-digit', month: 'short', hour: '2-digit', minute: '2-digit', hour12: false });
}

const signedMoney = (v: number) => `${v > 0.004 ? '+' : ''}${formatMoney(Math.abs(v) < 0.005 ? 0 : v)}`;
const pnlColor = (v: number | null | undefined) => (v == null || Math.abs(v) < 0.005 ? undefined : v > 0 ? 'green' : 'red');
const pips = (v: number | null | undefined) => (v == null ? '—' : `${v > 0 ? '+' : ''}${v.toFixed(1)} pips`);
const ms = (v: number | null | undefined) => (v == null ? '—' : `${v} ms`);
const winRate = (a: AccountHistory) => (a.wins + a.losses ? `${Math.round((a.wins / (a.wins + a.losses)) * 100)}%` : '—');

const th = (label: string) => (
  <Table.Th>
    <Text className="eyebrow">{label}</Text>
  </Table.Th>
);

function Cell({ children, c }: { children: ReactNode; c?: string }) {
  return (
    <Table.Td>
      <Text size="sm" className="tabular" c={c}>
        {children}
      </Text>
    </Table.Td>
  );
}

function Side({ side }: { side: TradeRow['side'] }) {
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

function StatCards({ a }: { a: AccountHistory }) {
  const c = a.copy;
  return (
    <SimpleGrid cols={{ base: 2, md: 3 }} spacing="md">
      <StatCard
        label="Net P/L"
        icon={<IconCash size={18} />}
        value={
          <Text span inherit c={pnlColor(a.netPnl)} data-testid="stat-net-pnl">
            {signedMoney(a.netPnl)}
          </Text>
        }
        hint={`From cTrader · costs ${formatMoney(a.costs)}`}
      />
      <StatCard label="Win rate" icon={<IconTrophy size={18} />} value={winRate(a)} hint={`${a.wins} won · ${a.losses} lost`} />
      <StatCard label="Closed trades" icon={<IconListNumbers size={18} />} value={a.trades} hint={c ? `${c.copies} copied by the copier` : 'On the master'} />
      {c && (
        <>
          <StatCard
            label="Slippage"
            icon={<IconArrowsDiff size={18} />}
            value={c.avgSlippagePips == null ? '—' : pips(Math.round(c.avgSlippagePips * 10) / 10)}
            hint={c.maxSlippagePips == null ? 'Measured on live copies' : `Average · worst ${pips(c.maxSlippagePips)}`}
          />
          <StatCard
            label="Copy latency"
            icon={<IconClock size={18} />}
            value={ms(c.latencyMedianMs)}
            hint={c.latencyP95Ms == null ? 'Master fill → follower fill' : `Median · 95% within ${c.latencyP95Ms} ms`}
          />
          <StatCard label="Missed copies" icon={<IconCircleOff size={18} />} value={c.missed} hint="Master trades not copied live" />
        </>
      )}
    </SimpleGrid>
  );
}

function ByAccount({ accounts, isMaster }: { accounts: AccountHistory[]; isMaster: (login: number) => boolean }) {
  return (
    <Card padding={0}>
      <Title order={4} p="md" pb="sm">
        By account
      </Title>
      <Table verticalSpacing={10} style={{ borderTop: '1px solid var(--mantine-color-default-border)' }}>
        <Table.Thead>
          <Table.Tr>
            {th('Account')}
            {th('Trades')}
            {th('Won / lost')}
            {th('Net P/L')}
            {th('Copies')}
            {th('Slippage')}
            {th('Latency')}
            {th('Missed')}
          </Table.Tr>
        </Table.Thead>
        <Table.Tbody>
          {accounts.map((a) => (
            <Table.Tr key={a.login} data-testid={`history-account-${a.login}`}>
              <Table.Td pl="md">
                <Group gap="xs" wrap="nowrap">
                  <Badge size="sm" color={isMaster(a.login) ? 'brand' : 'gray'} style={{ flexShrink: 0 }}>
                    {isMaster(a.login) ? 'Master' : 'Follower'}
                  </Badge>
                  <AccountName login={a.login} />
                </Group>
              </Table.Td>
              <Cell>{a.trades}</Cell>
              <Cell>
                {a.wins} / {a.losses}
              </Cell>
              <Cell c={pnlColor(a.netPnl)}>{signedMoney(a.netPnl)}</Cell>
              <Cell>{a.copy ? a.copy.copies : '—'}</Cell>
              <Cell>{a.copy?.avgSlippagePips == null ? '—' : pips(Math.round(a.copy.avgSlippagePips * 10) / 10)}</Cell>
              <Cell>{a.copy?.latencyMedianMs == null ? '—' : `${a.copy.latencyMedianMs} ms · 95% ≤ ${a.copy.latencyP95Ms}`}</Cell>
              <Cell>{a.copy ? a.copy.missed : '—'}</Cell>
            </Table.Tr>
          ))}
        </Table.Tbody>
      </Table>
    </Card>
  );
}

/** Latency of the copies in the period, oldest left. */
function LatencyChart({ points }: { points: LatencyPoint[] }) {
  const data = points.slice(-60).map((p) => ({ time: formatDateTime(p.timeMs), latency: p.latencyMs }));
  if (data.length < 2) return null;
  const sorted = data.map((d) => d.latency).sort((a, b) => a - b);
  const median = sorted[Math.ceil(sorted.length / 2) - 1];
  return (
    <Card data-testid="latency-chart">
      <Stack gap={0} mb="sm">
        <Title order={4}>Copy latency</Title>
        <Text size="sm" c="dimmed">
          Master fill → follower fill, last {data.length} live copies · median {median} ms (line)
        </Text>
      </Stack>
      <BarChart
        h={200}
        data={data}
        dataKey="time"
        series={[{ name: 'latency', label: 'Latency', color: 'brand.6' }]}
        unit=" ms"
        tickLine="y"
        gridAxis="x"
        withXAxis={false}
        maxBarWidth={28}
        referenceLines={[{ y: median, color: 'gray.6' }]}
      />
    </Card>
  );
}

function TradeNote({ t, isMaster }: { t: TradeRow; isMaster: boolean }) {
  const text = isMaster
    ? t.copies > 0
      ? `copied to ${t.copies} follower${t.copies > 1 ? 's' : ''}`
      : 'not copied'
    : t.copyOf != null
      ? `copy of master #${t.copyOf}`
      : 'not a copy (opened on this account)';
  return (
    <Text size="xs" c="dimmed" className="tabular">
      {text}
    </Text>
  );
}

function TradesTable({ trades, isMaster }: { trades: TradeRow[]; isMaster: (login: number) => boolean }) {
  return (
    <ScrollArea.Autosize mah={560}>
      <Table verticalSpacing={10} stickyHeader>
        <Table.Thead>
          <Table.Tr>
            {th('Closed')}
            {th('Account')}
            {th('Trade')}
            {th('Open → close')}
            {th('Pips / points')}
            {th('Net P/L')}
          </Table.Tr>
        </Table.Thead>
        <Table.Tbody>
          {trades.map((t, i) => (
            <Table.Tr key={`${t.login}-${t.positionId}-${t.closedMs}-${i}`} data-testid={`trade-${t.login}-${t.positionId}`}>
              <Cell>{formatDateTime(t.closedMs)}</Cell>
              <Table.Td>
                <AccountName login={t.login} />
              </Table.Td>
              <Table.Td>
                <Group gap={8} wrap="nowrap">
                  <Side side={t.side} />
                  <Text size="sm" className="tabular">
                    {formatLots(t.lots)} {t.symbol}
                  </Text>
                </Group>
                <TradeNote t={t} isMaster={isMaster(t.login)} />
              </Table.Td>
              <Cell>
                {formatPrice(t.openPrice)} → {formatPrice(t.closePrice)}
              </Cell>
              <Cell c={t.priceMove ? undefined : 'dimmed'}>{t.priceMove ? formatMove(t.priceMove) : '—'}</Cell>
              <Table.Td>
                <Text size="sm" fw={600} className="tabular" c={pnlColor(t.netPnl)}>
                  {signedMoney(t.netPnl)}
                </Text>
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
            <Table.Tr key={`${s.mode}-${s.id}`} data-testid={`skip-${s.id}`}>
              <Cell>{formatDateTime(s.timeMs)}</Cell>
              <Table.Td>
                <AccountName login={s.followerLogin} />
              </Table.Td>
              <Cell>
                #{s.masterPositionId}
                {s.symbol && ` ${s.symbol}`}
              </Cell>
              <Table.Td>
                <Group gap="xs" wrap="nowrap">
                  {s.mode === 'dryRun' && (
                    <Badge color="amber" size="sm" variant="light">
                      Dry run
                    </Badge>
                  )}
                  <Text size="sm">{s.reason.charAt(0).toUpperCase() + s.reason.slice(1)}</Text>
                </Group>
              </Table.Td>
            </Table.Tr>
          ))}
        </Table.Tbody>
      </Table>
    </ScrollArea.Autosize>
  );
}

export function History() {
  const { backend, overview, activity } = useCopier();
  const names = useAccountNames();
  const settings = overview?.settings ?? null;
  const [account, setAccount] = useState<string>(remembered?.account ?? 'all');
  const [period, setPeriod] = useState<HistoryPeriod>(remembered?.period ?? 'week');
  const [report, setReport] = useState<TradeHistory | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    remembered = { account, period };
  }, [account, period]);

  // Load at once when a filter changes, and again shortly after new activity
  // (closes reach cTrader's history right away). A newer load wins.
  const latest = useRef(0);
  const load = useCallback(() => {
    if (!settings) return;
    const id = ++latest.current;
    backend
      .history({ account: account === 'all' ? null : Number(account), period })
      .then((r) => {
        if (id === latest.current) {
          setReport(r);
          setError(null);
        }
      })
      .catch((e) => id === latest.current && setError(errorMessage(e)));
  }, [backend, account, period, settings]);
  useEffect(load, [load]);
  const activityCount = activity.length;
  const seenActivity = useRef(activityCount);
  useEffect(() => {
    if (activityCount === seenActivity.current) return;
    seenActivity.current = activityCount;
    const t = setTimeout(load, 1500);
    return () => clearTimeout(t);
  }, [activityCount, load]);

  const accountOptions = useMemo(() => {
    if (!settings) return [{ value: 'all', label: 'All accounts' }];
    // Grouped by copy set: master first, then its followers.
    return [
      { value: 'all', label: 'All accounts' },
      ...settings.sets.map((set) => ({
        group: setLabel(settings, set),
        items: [
          { value: String(set.master), label: `Master · ${names.text(set.master)}` },
          ...set.followers.map((f) => ({ value: String(f.login), label: `Follower · ${names.text(f.login)}` })),
        ],
      })),
    ];
  }, [settings, names]);

  const isMaster = (login: number) => !!settings?.sets.some((s) => s.master === login);
  const single = report && account !== 'all' ? report.accounts[0] : undefined;
  const empty = report != null && report.trades.length === 0 && report.skips.length === 0;

  return (
    <>
      <PageHeader
        title="Trade history"
        description={`Closed trades and their P/L as cTrader reports them, with how the copier did. "Today" starts at ${ftmoResetLocalTime()} your time (midnight in Prague, as FTMO counts it).`}
      />
      <Group mb="lg" gap="md" wrap="wrap">
        <Select data={accountOptions} value={account} onChange={(v) => setAccount(v ?? 'all')} allowDeselect={false} w={320} aria-label="Account" />
        <SegmentedControl
          value={period}
          onChange={(v) => setPeriod(v as HistoryPeriod)}
          data={[
            { value: 'today', label: 'Today' },
            { value: 'week', label: '7 days' },
          ]}
          aria-label="Period"
        />
      </Group>

      {!settings && (
        <Alert color="gray" mb="lg">
          Choose the master and followers under Copy settings to see their history.
        </Alert>
      )}
      {error && (
        <Alert color="red" mb="lg" title="Could not load the trade history">
          {error}
        </Alert>
      )}

      {!report && !error && settings && (
        <Stack gap="lg">
          <StatCardsSkeleton count={3} />
          <TableSkeleton />
        </Stack>
      )}
      {empty ? (
        <Card>
          <EmptyState
            icon={<IconHistory size={36} stroke={1.4} />}
            title={period === 'today' ? 'No closed trades today' : 'No closed trades in the last 7 days'}
            description="Trades appear here once they are closed (cTrader's deal history)."
          />
        </Card>
      ) : (
        report && (
          <Stack gap="lg">
            {single ? <StatCards a={single} /> : <ByAccount accounts={report.accounts} isMaster={isMaster} />}
            <LatencyChart points={report.latency} />
            <Card padding={0}>
              <Tabs defaultValue="trades">
                <Tabs.List px="md" pt="xs">
                  <Tabs.Tab value="trades">Closed trades ({report.trades.length})</Tabs.Tab>
                  <Tabs.Tab value="missed">Missed copies ({report.skips.length})</Tabs.Tab>
                </Tabs.List>
                <Tabs.Panel value="trades">
                  {report.trades.length ? (
                    <TradesTable trades={report.trades} isMaster={isMaster} />
                  ) : (
                    <Text c="dimmed" size="sm" p="lg">
                      No closed trades in this period.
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
