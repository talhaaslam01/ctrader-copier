import { Badge, Card, EmptyState, Group, Stack, Table, Text } from '@mantine/core';
import { IconArrowDownRight, IconArrowUpRight, IconChartCandle } from '@tabler/icons-react';
import type { PositionView } from '../api/types';
import { PageHeader } from '../components/PageHeader';
import { AccountName } from '../lib/accounts';
import { formatLots, formatPrice } from '../lib/format';
import { useCopier } from '../state/CopierContext';

function Side({ side }: { side: PositionView['side'] }) {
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

function protectionText(p: PositionView): string {
  return [
    p.tpLevels.length ? `${p.tpLevels.length} TP level${p.tpLevels.length > 1 ? 's' : ''}` : null,
    p.breakEven ? `Break-even ${p.breakEven.triggerPips}p+${p.breakEven.extraPips}p` : null,
    p.trailing ? 'Trailing stop' : null,
  ]
    .filter(Boolean)
    .join(' · ');
}

function Figure({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <Text className="eyebrow">{label}</Text>
      <Text fw={600} className="tabular">
        {value}
      </Text>
    </div>
  );
}

const th = (label: string) => (
  <Table.Th>
    <Text className="eyebrow">{label}</Text>
  </Table.Th>
);

export function Positions() {
  const { snapshot, status } = useCopier();
  const header = (
    <PageHeader
      title="Positions"
      description="Open master positions and their copies on each follower."
      actions={snapshot.master.length > 0 && snapshot.mode === 'dryRun' && <Badge color="amber">Dry run · copies are simulated</Badge>}
    />
  );

  if (snapshot.master.length === 0) {
    return (
      <>
        {header}
        <Card py={64}>
          <EmptyState
            icon={<IconChartCandle size={36} stroke={1.4} />}
            title={status.state === 'running' ? 'No open master positions' : 'The copier is not running'}
            description={status.state === 'running' ? 'Positions appear here as soon as the master opens a trade.' : 'Start the copier from the dashboard to track positions.'}
          />
        </Card>
      </>
    );
  }

  return (
    <>
      {header}
      <Stack gap="md">
        {snapshot.master.map((m) => {
          const copies = snapshot.followers.filter((f) => f.copiedFrom === m.positionId);
          const extras = protectionText(m);
          return (
            <Card key={m.positionId} padding={0} data-testid={`master-position-${m.positionId}`}>
              <Group justify="space-between" p="lg" pb="md" wrap="nowrap" align="flex-start">
                <Stack gap={2}>
                  <Group gap="sm">
                    <Text fw={600} size="lg">
                      {m.symbol}
                    </Text>
                    <Side side={m.side} />
                  </Group>
                  <Text size="xs" c="dimmed">
                    Master position #{m.positionId}
                    {extras && ` · ${extras}`}
                  </Text>
                </Stack>
                <Group gap={36} wrap="nowrap">
                  <Figure label="Lots" value={formatLots(m.lots)} />
                  <Figure label="Entry" value={formatPrice(m.entry)} />
                  <Figure label="Stop loss" value={formatPrice(m.stopLoss)} />
                  <Figure label="Take profit" value={formatPrice(m.takeProfit)} />
                </Group>
              </Group>
              {copies.length === 0 ? (
                <Text size="sm" c="dimmed" px="lg" pb="lg">
                  Not copied to any follower. See Activity for the reason.
                </Text>
              ) : (
                <Table verticalSpacing={10} style={{ borderTop: '1px solid var(--mantine-color-default-border)' }}>
                  <Table.Thead>
                    <Table.Tr>
                      {th('Follower')}
                      {th('Position')}
                      {th('Lots')}
                      {th('Entry')}
                      {th('Stop loss')}
                      {th('Take profit')}
                      {th('Protection')}
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {copies.map((c) => (
                      <Table.Tr key={`${c.login}-${c.positionId}`}>
                        <Table.Td pl="lg">
                          <AccountName login={c.login} />
                        </Table.Td>
                        <Table.Td>
                          {c.simulated ? (
                            <Badge color="amber" size="sm">
                              Simulated
                            </Badge>
                          ) : (
                            <Text size="sm" className="tabular">
                              #{c.positionId}
                            </Text>
                          )}
                        </Table.Td>
                        {[formatLots(c.lots), formatPrice(c.entry), formatPrice(c.stopLoss), formatPrice(c.takeProfit)].map((v, i) => (
                          <Table.Td key={i}>
                            <Text size="sm" className="tabular">
                              {v}
                            </Text>
                          </Table.Td>
                        ))}
                        <Table.Td>
                          <Text size="sm" c="dimmed">
                            {protectionText(c) || '—'}
                          </Text>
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
