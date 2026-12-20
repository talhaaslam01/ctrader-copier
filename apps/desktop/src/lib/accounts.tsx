import { Group, Stack, Text } from '@mantine/core';
import type { AccountSummary, CopierSettings } from '../api/types';
import { useCopier } from '../state/CopierContext';
import { formatMoney, titleCase } from './format';

/** The display name given to an account, if any. */
export function accountName(settings: CopierSettings | null | undefined, login: number | null | undefined): string | null {
  if (login == null) return null;
  const name = settings?.names?.[String(login)]?.trim();
  return name ? name : null;
}

/** "Funded 100k (5100002)" or just "5100002". */
export function accountText(settings: CopierSettings | null | undefined, login: number): string {
  const name = accountName(settings, login);
  return name ? `${name} (${login})` : String(login);
}

/** Looks up names using the saved settings. */
export function useAccountNames() {
  const { overview } = useCopier();
  const settings = overview?.settings;
  return {
    name: (login: number | null | undefined) => accountName(settings, login),
    text: (login: number) => accountText(settings, login),
  };
}

/** Name with the login in muted text; just the login when unnamed. */
export function AccountName({ login, size = 'sm' }: { login: number; size?: string }) {
  const { name } = useAccountNames();
  const n = name(login);
  return n ? (
    <Text size={size} span>
      {n}{' '}
      <Text span c="dimmed" size={size} className="tabular">
        {login}
      </Text>
    </Text>
  ) : (
    <Text size={size} span className="tabular">
      {login}
    </Text>
  );
}

/** One-line account details: "FTMO Platform · Demo · Hedged · 1:100". */
export function accountMeta(a: AccountSummary): string {
  return [a.broker ?? 'cTrader', titleCase(a.environment), titleCase(a.accountType), a.leverage ? `1:${a.leverage}` : null].filter(Boolean).join(' · ');
}

/** Rich row used in account pickers: name, login, balance and details. */
export function AccountOption({ account, name }: { account: AccountSummary; name: string | null }) {
  return (
    <Group justify="space-between" wrap="nowrap" gap="lg" w="100%">
      <Stack gap={0} style={{ minWidth: 0 }}>
        <Text size="sm" fw={500} truncate>
          {name ?? <span className="tabular">{account.login}</span>}
          {name && (
            <Text span c="dimmed" size="sm" className="tabular">
              {' '}
              {account.login}
            </Text>
          )}
        </Text>
        <Text size="xs" c="dimmed" truncate>
          {accountMeta(account)}
        </Text>
      </Stack>
      <Text size="sm" fw={500} className="tabular" style={{ whiteSpace: 'nowrap' }}>
        {formatMoney(account.balance, account.currency)}
      </Text>
    </Group>
  );
}
