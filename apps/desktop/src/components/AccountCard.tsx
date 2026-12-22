import { Badge, Card, Group, Progress, SimpleGrid, Stack, Text, Tooltip } from '@mantine/core';
import type { AccountLive, AccountSummary, FollowerSettings, RiskStatus, RiskView } from '../api/types';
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

const SIZE_SOURCE: Record<RiskStatus['accountSizeSource'], string> = {
  settings: 'copy settings',
  initialDeposit: 'first deposit',
  startingBalance: 'balance at start, set it in copy settings',
};

const signed = (v: number) => `${v > 0.004 ? '+' : ''}${formatMoney(Math.abs(v) < 0.005 ? 0 : v)}`;
const pnlColor = (v: number) => (Math.abs(v) < 0.005 ? 'dimmed' : v > 0 ? 'green' : 'red');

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

/** Guard: the running copier's verdict for a follower; otherwise how close the account is to a limit. */
function LimitBadge({ risk, guard }: { risk: RiskStatus | null; guard: RiskView | undefined }) {
  if (guard?.blocked) {
    return (
      <Tooltip label={`${guard.blocked}. New trades are not copied to this account.`} multiline w={320}>
        <Badge color="red">Guard active</Badge>
      </Tooltip>
    );
  }
  if (!risk) return null;
  if (risk.blocked) {
    return (
      <Tooltip label={risk.blocked} multiline w={320}>
        <Badge color="amber">Near a limit</Badge>
      </Tooltip>
    );
  }
  return <Badge color="green">Within limits</Badge>;
}

export function AccountCard({
  account,
  live,
  role,
  name,
  follower,
  guard,
}: {
  account: AccountSummary;
  live?: AccountLive;
  role: Role;
  name: string | null;
  follower?: FollowerSettings;
  /** The copier's loss guard for this follower, while it runs. */
  guard?: RiskView;
}) {
  const paused = role === 'follower' && follower?.enabled === false;
  const balance = live?.balance ?? account.balance;
  const equity = live?.equity ?? account.equity;
  const open = live?.openPositions ?? account.openPositions ?? 0;
  const risk = live?.risk ?? null;
  const login = account.login ?? account.ctidTraderAccountId;

  return (
    <Card padding="md" style={{ opacity: role === 'unused' ? 0.7 : 1 }} data-testid={`account-${login}`}>
      <Group justify="space-between" mb="sm" wrap="nowrap">
        <Group gap="xs" wrap="nowrap" style={{ minWidth: 0 }}>
          {role === 'master' ? (
            <Badge color="brand">Master</Badge>
          ) : role === 'follower' ? (
            <Badge color="gray">{paused ? 'Follower · paused' : 'Follower'}</Badge>
          ) : (
            <Badge color="gray" variant="outline">
              Not used
            </Badge>
          )}
          <Text fw={600} size="md" truncate>
            {name ?? (
              <Text span c="dimmed" fw={500}>
                Unnamed account
              </Text>
            )}
          </Text>
          <Text size="sm" c="dimmed" className="tabular">
            {account.login ?? `#${account.ctidTraderAccountId}`}
          </Text>
        </Group>
        {!account.error && <LimitBadge risk={risk} guard={guard} />}
      </Group>

      {account.error ? (
        <Text c="red" size="sm">
          {account.error}
        </Text>
      ) : (
        <Stack gap="sm">
          <Group justify="space-between" align="flex-start" wrap="nowrap">
            <Stack gap={0}>
              <Text fw={600} fz={24} className="tabular" lh={1.25}>
                {formatMoney(balance, account.currency)}
              </Text>
              {equity != null && balance != null && <EquityLine equity={equity} balance={balance} open={open} />}
            </Stack>
            {risk && equity != null && balance != null && (
              <Stack gap={0} align="flex-end" data-testid={`today-${login}`}>
                <Text className="eyebrow">Today</Text>
                <Text fw={600} fz={20} className="tabular" lh={1.3} c={pnlColor(equity - risk.dayStartBalance)}>
                  {signed(equity - risk.dayStartBalance)}
                </Text>
                <Text size="xs" c="dimmed" className="tabular">
                  {Math.abs(equity - balance) >= 0.005 || open > 0
                    ? `${signed(balance - risk.dayStartBalance)} closed · ${signed(equity - balance)} open`
                    : 'closed trades'}
                </Text>
              </Stack>
            )}
          </Group>

          {risk && (
            <>
              <SimpleGrid cols={2} spacing="lg">
                <Meter label="Daily loss" pct={risk.dailyUsedPct} floor={risk.dailyFloor} />
                <Meter label="Max loss" pct={risk.maxUsedPct} floor={risk.maxFloor} />
              </SimpleGrid>
              <Text size="xs" c={risk.accountSizeSource === 'startingBalance' ? 'amber' : 'dimmed'} className="tabular" data-testid={`risk-basis-${login}`}>
                Account size {formatMoney(risk.accountSize)} ({SIZE_SOURCE[risk.accountSizeSource]}) · day started at {formatMoney(risk.dayStartBalance)}
              </Text>
            </>
          )}
          <Text size="xs" c="dimmed">
            {accountMeta(account)}
          </Text>
        </Stack>
      )}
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
