import { Badge, Card, Divider, Group, SimpleGrid, Stack, Text } from '@mantine/core';
import type { AccountSummary, FollowerSettings } from '../api/types';
import { formatMoney } from '../lib/format';

type Role = 'master' | 'follower' | 'unused';

function Field({ label, value }: { label: string; value: React.ReactNode }) {
  return (
    <div>
      <Text size="xs" c="dimmed">
        {label}
      </Text>
      <Text size="sm" fw={600} className="tabular">
        {value}
      </Text>
    </div>
  );
}

export function AccountCard({ account, role, follower }: { account: AccountSummary; role: Role; follower?: FollowerSettings }) {
  const roleBadge =
    role === 'master' ? (
      <Badge color="cyan">Master</Badge>
    ) : role === 'follower' ? (
      <Badge color={follower?.enabled === false ? 'gray' : 'teal'}>{follower?.enabled === false ? 'Follower · off' : 'Follower'}</Badge>
    ) : (
      <Badge color="gray" variant="outline">
        Not used
      </Badge>
    );

  return (
    <Card padding="md" style={{ opacity: role === 'unused' ? 0.75 : 1 }}>
      <Group justify="space-between" mb={6}>
        {roleBadge}
        <Badge color={account.environment === 'live' ? 'orange' : 'blue'} variant="dot">
          {account.environment}
        </Badge>
      </Group>
      <Text fw={700} fz={22} className="tabular">
        {account.login ?? `#${account.ctidTraderAccountId}`}
      </Text>
      <Text size="sm" c="dimmed">
        {account.broker ?? 'cTrader'} · {account.accountType}
      </Text>
      {account.error ? (
        <Text c="red" size="sm" mt="sm">
          {account.error}
        </Text>
      ) : (
        <SimpleGrid cols={2} mt="sm" spacing="xs">
          <Field label="Balance" value={formatMoney(account.balance)} />
          <Field label="Leverage" value={account.leverage ? `1:${account.leverage}` : '—'} />
        </SimpleGrid>
      )}
      {role === 'follower' && follower && (
        <>
          <Divider my="sm" />
          <Stack gap={4}>
            <Group gap={6}>
              <Badge variant="default" className="tabular">
                ×{follower.multiplier}
              </Badge>
              <Badge variant="default">{follower.sl_tp_mode === 'relative' ? 'Relative SL/TP' : 'Absolute SL/TP'}</Badge>
              <Badge variant="default">{follower.max_slippage_pips != null ? `≤ ${follower.max_slippage_pips} pips slippage` : 'Any slippage'}</Badge>
              {follower.max_lots != null && <Badge variant="default">Max {follower.max_lots} lots</Badge>}
              {follower.symbols && <Badge variant="default">{follower.symbols.length} symbols</Badge>}
            </Group>
          </Stack>
        </>
      )}
    </Card>
  );
}
