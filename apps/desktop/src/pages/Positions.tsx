import { Badge, Card, EmptyState, Group, Stack, Table, Text } from '@mantine/core';
import { IconArrowDownRight, IconArrowUpRight, IconChartCandle } from '@tabler/icons-react';
import type { PositionView } from '../api/types';
import { PageHeader } from '../components/PageHeader';
import { formatLots, formatPrice } from '../lib/format';
import { useCopier } from '../state/CopierContext';

function SideBadge({ side }: { side: PositionView['side'] }) {
  return side === 'Buy' ? (
    <Badge color="teal" leftSection={<IconArrowUpRight size={12} />}>
      Buy
    </Badge>
  ) : (
    <Badge color="red" leftSection={<IconArrowDownRight size={12} />}>
      Sell
    </Badge>
  );
}

function Extras({ p }: { p: PositionView }) {
  return (
    <Group gap={4}>
      {p.tpLevels.length > 0 && (
        <Badge variant="default" size="sm" title={p.tpLevels.map((l) => `${formatPrice(l.price)} × ${formatLots(l.lots)}`).join(', ')}>
          {p.tpLevels.length} TP level{p.tpLevels.length > 1 ? 's' : ''}
        </Badge>
      )}
      {p.breakEven && (
        <Badge variant="default" size="sm">
          BE {p.breakEven.triggerPips}p+{p.breakEven.extraPips}p
        </Badge>
      )}
      {p.trailing && (
        <Badge variant="default" size="sm">
          Trailing
        </Badge>
      )}
    </Group>
  );
}

function Num({ children }: { children: React.ReactNode }) {
  return (
    <Text size="sm" className="tabular">
      {children}
    </Text>
  );
}

export function Positions() {
  const { snapshot, status } = useCopier();

  if (snapshot.master.length === 0) {
    return (
      <>
        <PageHeader title="Positions" description="Open master positions and their copies on each follower." />
        <Card py={60}>
          <EmptyState
            icon={<IconChartCandle size={40} stroke={1.4} />}
            title={status.state === 'running' ? 'No open master positions' : 'The copier is not running'}
            description={
              status.state === 'running'
                ? 'Positions appear here as soon as the master opens a trade.'
                : 'Start the copier from the dashboard to track positions.'
            }
          />
        </Card>
      </>
    );
  }

  return (
    <>
      <PageHeader
        title="Positions"
        description="Open master positions and their copies on each follower."
        actions={snapshot.mode === 'dryRun' && <Badge color="violet">Dry run — copies are simulated</Badge>}
      />
      <Stack gap="md">
        {snapshot.master.map((m) => {
          const copies = snapshot.followers.filter((f) => f.copiedFrom === m.positionId);
          return (
            <Card key={m.positionId} padding="md" data-testid={`master-position-${m.positionId}`}>
              <Group justify="space-between" mb="sm" wrap="nowrap">
                <Group gap="sm">
                  <Text fw={700} fz="lg">
                    {m.symbol}
                  </Text>
                  <SideBadge side={m.side} />
                  <Text c="dimmed" size="sm" className="tabular">
                    master #{m.positionId}
                  </Text>
                  <Extras p={m} />
                </Group>
                <Group gap="xl" wrap="nowrap">
                  {(
                    [
                      ['Lots', formatLots(m.lots)],
                      ['Entry', formatPrice(m.entry)],
                      ['SL', formatPrice(m.stopLoss)],
                      ['TP', formatPrice(m.takeProfit)],
                    ] as const
                  ).map(([label, value]) => (
                    <div key={label}>
                      <Text size="xs" c="dimmed">
                        {label}
                      </Text>
                      <Text fw={600} className="tabular">
                        {value}
                      </Text>
                    </div>
                  ))}
                </Group>
              </Group>
              {copies.length === 0 ? (
                <Text size="sm" c="dimmed">
                  Not copied to any follower (see Activity for the reason).
                </Text>
              ) : (
                <Table verticalSpacing={6} withTableBorder>
                  <Table.Thead>
                    <Table.Tr>
                      <Table.Th>Follower</Table.Th>
                      <Table.Th>Position</Table.Th>
                      <Table.Th>Lots</Table.Th>
                      <Table.Th>Entry</Table.Th>
                      <Table.Th>SL</Table.Th>
                      <Table.Th>TP</Table.Th>
                      <Table.Th>Protection</Table.Th>
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {copies.map((c) => (
                      <Table.Tr key={`${c.login}-${c.positionId}`}>
                        <Table.Td>
                          <Num>{c.login}</Num>
                        </Table.Td>
                        <Table.Td>
                          {c.simulated ? (
                            <Badge color="violet" size="sm">
                              Simulated
                            </Badge>
                          ) : (
                            <Num>#{c.positionId}</Num>
                          )}
                        </Table.Td>
                        <Table.Td>
                          <Num>{formatLots(c.lots)}</Num>
                        </Table.Td>
                        <Table.Td>
                          <Num>{formatPrice(c.entry)}</Num>
                        </Table.Td>
                        <Table.Td>
                          <Num>{formatPrice(c.stopLoss)}</Num>
                        </Table.Td>
                        <Table.Td>
                          <Num>{formatPrice(c.takeProfit)}</Num>
                        </Table.Td>
                        <Table.Td>
                          <Extras p={c} />
                        </Table.Td>
                      </Table.Tr>
                    ))}
                  </Table.Tbody>
                </Table>
              )}
            </Card>
          );
        })}
      </Stack>
    </>
  );
}
