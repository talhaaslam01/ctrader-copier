import { Badge, Card, Group, Stack, Text } from '@mantine/core';
import type { AccountSummary, FollowerSettings } from '../api/types';
import { accountMeta } from '../lib/accounts';
import { formatMoney } from '../lib/format';

type Role = 'master' | 'follower' | 'unused';

function followerSummary(f: FollowerSettings): string {
  return [
    `×${f.multiplier}`,
    f.sl_tp_mode === 'relative' ? 'Relative SL/TP' : 'Absolute SL/TP',
    f.max_slippage_pips != null ? `≤ ${f.max_slippage_pips} pips slippage` : 'Any slippage',
    f.max_lots != null ? `max ${f.max_lots} lots` : null,
    f.symbols ? `${f.symbols.length} symbols` : null,
  ]
    .filter(Boolean)
    .join(' · ');
}

export function AccountCard({ account, role, name, follower }: { account: AccountSummary; role: Role; name: string | null; follower?: FollowerSettings }) {
  const paused = role === 'follower' && follower?.enabled === false;
  return (
    <Card padding="md" style={{ opacity: role === 'unused' ? 0.7 : 1 }}>
      <Group justify="space-between" mb="sm">
        {role === 'master' ? (
          <Badge color="brand">Master</Badge>
        ) : role === 'follower' ? (
          <Badge color="gray">{paused ? 'Follower · paused' : 'Follower'}</Badge>
        ) : (
          <Badge color="gray" variant="outline">
            Not used
          </Badge>
        )}
        <Text size="xs" c="dimmed" className="tabular">
          {account.login ?? `#${account.ctidTraderAccountId}`}
        </Text>
      </Group>
      <Stack gap={2}>
        <Text fw={600} size="md" truncate>
          {name ?? <Text span c="dimmed" fw={500}>Unnamed account</Text>}
        </Text>
        {account.error ? (
          <Text c="red" size="sm">
            {account.error}
          </Text>
        ) : (
          <>
            <Text fw={600} fz={22} className="tabular" lh={1.3}>
              {formatMoney(account.balance, account.currency)}
            </Text>
            {account.equity != null && account.balance != null && <EquityLine equity={account.equity} balance={account.balance} open={account.openPositions ?? 0} />}
          </>
        )}
        <Text size="xs" c="dimmed">
          {accountMeta(account)}
        </Text>
      </Stack>
      {role === 'follower' && follower && (
        <Text size="xs" c="dimmed" mt="sm" pt="sm" style={{ borderTop: '1px solid var(--mantine-color-default-border)' }}>
          {followerSummary(follower)}
        </Text>
      )}
    </Card>
  );
}

/** Shown while positions are open (even at exactly 0.00 floating P/L) or when equity differs from the balance. */
function EquityLine({ equity, balance, open }: { equity: number; balance: number; open: number }) {
  const pnl = equity - balance;
  const flat = Math.abs(pnl) < 0.005;
  if (flat && open === 0) return null;
  return (
    <Text size="sm" className="tabular" c={flat ? 'dimmed' : pnl > 0 ? 'green' : 'red'} data-testid="equity-line">
      Equity {formatMoney(equity)} ({pnl > 0 && !flat ? '+' : ''}
      {formatMoney(flat ? 0 : pnl)})
    </Text>
  );
}
