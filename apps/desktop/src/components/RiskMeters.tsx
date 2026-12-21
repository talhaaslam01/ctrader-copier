import { Badge, Card, Group, Progress, SimpleGrid, Stack, Text, Title, Tooltip } from '@mantine/core';
import type { RiskView } from '../api/types';
import { AccountName } from '../lib/accounts';
import { formatMoney } from '../lib/format';

function meterColor(pct: number): string {
  return pct >= 80 ? 'red' : pct >= 50 ? 'amber' : 'green';
}

function Meter({ label, pct, floor }: { label: string; pct: number | null; floor: number | null }) {
  if (pct == null) {
    return (
      <div>
        <Text size="xs" c="dimmed">
          {label}
        </Text>
        <Text size="sm" c="dimmed">
          Off
        </Text>
      </div>
    );
  }
  return (
    <div>
      <Group justify="space-between" mb={4}>
        <Text size="xs" c="dimmed">
          {label}
        </Text>
        <Text size="xs" className="tabular" fw={500}>
          {pct.toFixed(0)}% used
        </Text>
      </Group>
      <Progress value={Math.min(pct, 100)} color={meterColor(pct)} size="md" radius="xl" aria-label={`${label}: ${pct.toFixed(0)}% used`} />
      {floor != null && (
        <Text size="xs" c="dimmed" mt={4} className="tabular">
          Limit at {formatMoney(floor)}
        </Text>
      )}
    </div>
  );
}

const SIZE_SOURCE: Record<RiskView['accountSizeSource'], string> = {
  settings: 'copy settings',
  initialDeposit: 'first deposit',
  startingBalance: 'balance at start, set it in copy settings',
};

/** Per-follower FTMO loss-limit usage (shown while the copier runs). */
export function RiskMeters({ risk }: { risk: RiskView[] }) {
  if (risk.length === 0) return null;
  return (
    <div>
      <Title order={4} mb="sm">
        Loss limits
      </Title>
      <SimpleGrid cols={{ base: 1, md: 2 }} spacing="md">
        {risk.map((r) => (
          <Card key={r.login} padding="md" data-testid={`risk-${r.login}`}>
            <Group justify="space-between" mb="sm" wrap="nowrap">
              <Stack gap={0}>
                <AccountName login={r.login} />
                <Text size="xs" c="dimmed" className="tabular">
                  Equity {formatMoney(r.equity)} · balance {formatMoney(r.balance)}
                </Text>
              </Stack>
              {r.blocked ? (
                <Tooltip label={r.blocked} multiline w={320}>
                  <Badge color="red">Guard active</Badge>
                </Tooltip>
              ) : (
                <Badge color="green">Within limits</Badge>
              )}
            </Group>
            <Text size="xs" c={r.accountSizeSource === 'startingBalance' ? 'amber' : 'dimmed'} className="tabular" mt={-6} mb="sm" data-testid={`risk-basis-${r.login}`}>
              Account size {formatMoney(r.accountSize)} ({SIZE_SOURCE[r.accountSizeSource]}) · day started at {formatMoney(r.dayStartBalance)}
            </Text>
            <SimpleGrid cols={2} spacing="lg">
              <Meter label="Daily loss" pct={r.dailyUsedPct} floor={r.dailyFloor} />
              <Meter label="Max loss" pct={r.maxUsedPct} floor={r.maxFloor} />
            </SimpleGrid>
          </Card>
        ))}
      </SimpleGrid>
    </div>
  );
}
