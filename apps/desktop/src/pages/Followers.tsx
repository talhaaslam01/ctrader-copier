import {
  ActionIcon,
  Alert,
  Badge,
  Button,
  Card,
  Group,
  Menu,
  NumberInput,
  SegmentedControl,
  Select,
  SimpleGrid,
  Stack,
  Switch,
  TagsInput,
  Text,
  TextInput,
  Title,
  Tooltip,
} from '@mantine/core';
import { useForm } from '@mantine/form';
import { notifications } from '@mantine/notifications';
import { IconDeviceFloppy, IconPlus, IconTrash } from '@tabler/icons-react';
import { useEffect, useMemo } from 'react';
import { errorMessage } from '../api/backend';
import type { AccountSummary, CopierSettings, SlTpMode } from '../api/types';
import { InfoNote } from '../components/InfoNote';
import { PageHeader } from '../components/PageHeader';
import { AccountOption, accountMeta } from '../lib/accounts';
import { formatMoney, ftmoResetLocalTime } from '../lib/format';
import { useCopier } from '../state/CopierContext';

const MAX_NAME = 60;

interface FollowerForm {
  login: number;
  name: string;
  enabled: boolean;
  multiplier: number | string;
  slTpMode: SlTpMode;
  maxSlippage: number | string;
  missedMax: number | string;
  maxLots: number | string;
  accountSize: number | string;
  dailyPct: number | string;
  maxPct: number | string;
  bufferPct: number | string;
  maxPositions: number | string;
  symbols: string[];
}

export interface FormValues {
  master: string | null;
  masterName: string;
  followers: FollowerForm[];
  /** Names of accounts not shown in the form (kept as they are). */
  otherNames: Record<string, string>;
}

const blank = (v: number | string) => v === '' || v === null || v === undefined;

export function toFormValues(settings: CopierSettings | null): FormValues {
  if (!settings) return { master: null, masterName: '', followers: [], otherNames: {} };
  const names = settings.names ?? {};
  const shown = new Set([settings.master, ...settings.followers.map((f) => f.login)].map(String));
  return {
    master: String(settings.master),
    masterName: names[String(settings.master)] ?? '',
    followers: settings.followers.map((f) => ({
      login: f.login,
      name: names[String(f.login)] ?? '',
      enabled: f.enabled,
      multiplier: f.multiplier,
      slTpMode: f.sl_tp_mode,
      maxSlippage: f.max_slippage_pips ?? '',
      missedMax: f.missed_trade_max_pips ?? '',
      maxLots: f.max_lots ?? '',
      accountSize: f.account_size ?? '',
      dailyPct: f.daily_loss_limit_pct ?? '',
      maxPct: f.max_loss_limit_pct ?? '',
      bufferPct: f.loss_guard_buffer_pct,
      maxPositions: f.max_open_positions ?? '',
      symbols: f.symbols ?? [],
    })),
    otherNames: Object.fromEntries(Object.entries(names).filter(([login]) => !shown.has(login))),
  };
}

export function toSettings(values: FormValues): CopierSettings {
  const names: Record<string, string> = { ...values.otherNames };
  const setName = (login: number | string, name: string) => {
    if (name.trim()) names[String(login)] = name.trim();
    else delete names[String(login)];
  };
  if (values.master) setName(values.master, values.masterName);
  values.followers.forEach((f) => setName(f.login, f.name));
  return {
    master: Number(values.master),
    followers: values.followers.map((f) => ({
      login: f.login,
      enabled: f.enabled,
      multiplier: Number(f.multiplier),
      sl_tp_mode: f.slTpMode,
      max_slippage_pips: blank(f.maxSlippage) ? null : Number(f.maxSlippage),
      missed_trade_max_pips: blank(f.missedMax) ? null : Number(f.missedMax),
      max_lots: blank(f.maxLots) ? null : Number(f.maxLots),
      account_size: blank(f.accountSize) ? null : Number(f.accountSize),
      daily_loss_limit_pct: blank(f.dailyPct) ? null : Number(f.dailyPct),
      max_loss_limit_pct: blank(f.maxPct) ? null : Number(f.maxPct),
      loss_guard_buffer_pct: blank(f.bufferPct) ? 0 : Number(f.bufferPct),
      max_open_positions: blank(f.maxPositions) ? null : Number(f.maxPositions),
      symbols: f.symbols.length ? f.symbols.map((s) => s.trim().toUpperCase()).filter(Boolean) : null,
    })),
    names,
  };
}

function newFollower(login: number, name: string): FollowerForm {
  return {
    login,
    name,
    enabled: true,
    multiplier: 1,
    slTpMode: 'relative',
    maxSlippage: 3,
    missedMax: 3,
    maxLots: '',
    accountSize: '',
    dailyPct: 5,
    maxPct: 10,
    bufferPct: 1,
    maxPositions: '',
    symbols: [],
  };
}

function AccountHeader({ login, name, account }: { login: number; name: string; account?: AccountSummary }) {
  return (
    <Stack gap={0}>
      <Text fw={600} size="md">
        {name.trim() || <Text span c="dimmed" fw={500}>Unnamed account</Text>}{' '}
        <Text span c="dimmed" size="sm" fw={400} className="tabular">
          {login}
        </Text>
      </Text>
      <Text size="xs" c="dimmed">
        {account ? `${formatMoney(account.balance, account.currency)} · ${accountMeta(account)}` : 'Account details unavailable (sign in to load them)'}
      </Text>
    </Stack>
  );
}

const nameRule = (v: string) => (v.trim().length > MAX_NAME ? `At most ${MAX_NAME} characters` : null);

export function Followers() {
  const { overview, accounts, status, saveSettings } = useCopier();
  const settings = overview?.settings ?? null;
  const form = useForm<FormValues>({
    initialValues: toFormValues(settings),
    validate: {
      master: (v) => (v ? null : 'Choose the master account'),
      masterName: nameRule,
      followers: {
        name: nameRule,
        multiplier: (v) => (!blank(v) && Number(v) > 0 ? null : 'Must be greater than 0'),
        maxSlippage: (v) => (blank(v) || Number(v) >= 0 ? null : 'Cannot be negative'),
        missedMax: (v) => (blank(v) || Number(v) >= 0 ? null : 'Cannot be negative'),
        maxLots: (v) => (blank(v) || Number(v) > 0 ? null : 'Must be greater than 0'),
        accountSize: (v) => (blank(v) || Number(v) > 0 ? null : 'Must be greater than 0'),
        dailyPct: (v) => (blank(v) || (Number(v) > 0 && Number(v) <= 100) ? null : 'Between 0 and 100'),
        maxPct: (v) => (blank(v) || (Number(v) > 0 && Number(v) <= 100) ? null : 'Between 0 and 100'),
        bufferPct: (v) => (blank(v) || Number(v) >= 0 ? null : 'Cannot be negative'),
        maxPositions: (v) => (blank(v) || (Number.isInteger(Number(v)) && Number(v) >= 1) ? null : 'At least 1'),
        login: (v, values) => (String(v) === values.master ? 'The master cannot also be a follower' : null),
      },
    },
  });

  // Load saved settings once they arrive (unless the user already edited).
  useEffect(() => {
    if (!form.isDirty()) {
      const values = toFormValues(settings);
      form.setValues(values);
      form.resetDirty(values);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings]);

  const byLogin = useMemo(() => new Map((accounts ?? []).filter((a) => a.login).map((a) => [a.login!, a])), [accounts]);
  const knownName = (login: number) => {
    const v = form.values;
    if (String(login) === v.master) return v.masterName;
    return v.followers.find((f) => f.login === login)?.name ?? v.otherNames[String(login)] ?? settings?.names?.[String(login)] ?? '';
  };

  const masterOptions = useMemo(() => {
    const logins = new Set<number>([...byLogin.keys(), ...(settings ? [settings.master] : [])]);
    return [...logins].sort().map((l) => {
      const name = knownName(l);
      return { value: String(l), label: name ? `${name} · ${l}` : String(l) };
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [byLogin, settings, form.values.masterName, form.values.followers]);

  const addable = [...byLogin.values()].filter((a) => String(a.login) !== form.values.master && !form.values.followers.some((f) => f.login === a.login));

  const changeMaster = (value: string | null) => {
    const v = form.values;
    const names = { ...v.otherNames };
    if (v.master && v.masterName.trim()) names[v.master] = v.masterName.trim();
    const newName = value ? (names[value] ?? v.followers.find((f) => String(f.login) === value)?.name ?? '') : '';
    if (value) delete names[value];
    form.setValues({ master: value, masterName: newName, otherNames: names });
  };

  const submit = form.onSubmit(async (values) => {
    if (values.followers.length === 0) {
      notifications.show({ color: 'red', title: 'Add a follower', message: 'At least one follower account is needed.' });
      return;
    }
    try {
      await saveSettings(toSettings(values));
      form.resetDirty();
      notifications.show({
        color: 'green',
        title: 'Settings saved',
        message: status.state === 'stopped' ? 'They apply the next time you start the copier.' : 'Restart the copier to apply them.',
      });
    } catch (e) {
      notifications.show({ color: 'red', title: 'Could not save', message: errorMessage(e) });
    }
  });

  return (
    <form onSubmit={submit}>
      <PageHeader
        title="Copy settings"
        description="Which account is copied, where to, and how."
        actions={
          <>
            <Button variant="default" disabled={!form.isDirty()} onClick={() => form.reset()}>
              Discard changes
            </Button>
            <Button type="submit" leftSection={<IconDeviceFloppy size={16} />} disabled={!form.isDirty()}>
              Save
            </Button>
          </>
        }
      />
      <Stack gap="lg">
        {status.state !== 'stopped' && (
          <InfoNote>The copier is running. Saved changes take effect after you stop and start it again.</InfoNote>
        )}

        <Card>
          <Title order={4}>Master account</Title>
          <Text size="sm" c="dimmed" mb="md">
            Trades placed on this account are copied to the followers below.
          </Text>
          <SimpleGrid cols={{ base: 1, md: 2 }} spacing="md">
            <Select
              label="Account"
              data={masterOptions}
              placeholder="Choose an account"
              searchable
              nothingFoundMessage="No matching account"
              allowDeselect={false}
              maxDropdownHeight={320}
              value={form.values.master}
              onChange={changeMaster}
              error={form.errors.master}
              renderOption={({ option }) => {
                const a = byLogin.get(Number(option.value));
                return a ? <AccountOption account={a} name={knownName(a.login!) || null} /> : <Text size="sm">{option.label}</Text>;
              }}
              comboboxProps={{ width: 460, position: 'bottom-start' }}
            />
            <TextInput label="Name" placeholder="e.g. FTMO 10k Challenge" maxLength={MAX_NAME} {...form.getInputProps('masterName')} />
          </SimpleGrid>
          {form.values.master && (
            <Text size="xs" c="dimmed" mt="sm">
              {(() => {
                const a = byLogin.get(Number(form.values.master));
                return a ? `${formatMoney(a.balance, a.currency)} · ${accountMeta(a)}` : '';
              })()}
            </Text>
          )}
        </Card>

        <Group justify="space-between" mt="xs">
          <div>
            <Title order={4}>Followers</Title>
            <Text size="sm" c="dimmed">
              Accounts that copy the master.
            </Text>
          </div>
          <Menu position="bottom-end" width={440} disabled={addable.length === 0}>
            <Menu.Target>
              <Button variant="default" leftSection={<IconPlus size={16} />} disabled={addable.length === 0}>
                Add follower
              </Button>
            </Menu.Target>
            <Menu.Dropdown>
              {addable.map((a) => (
                <Menu.Item key={a.login} onClick={() => form.insertListItem('followers', newFollower(a.login!, knownName(a.login!)))}>
                  <AccountOption account={a} name={knownName(a.login!) || null} />
                </Menu.Item>
              ))}
            </Menu.Dropdown>
          </Menu>
        </Group>

        {form.values.followers.length === 0 && (
          <Text c="dimmed" size="sm">
            No followers yet. Use “Add follower” to choose accounts that copy the master.
          </Text>
        )}

        {form.values.followers.map((f, i) => (
          <Card key={f.login} data-testid={`follower-${f.login}`}>
            <Group justify="space-between" align="flex-start" mb="lg" wrap="nowrap">
              <Group gap="sm" align="flex-start">
                <AccountHeader login={f.login} name={f.name} account={byLogin.get(f.login)} />
                {!f.enabled && <Badge color="gray">Paused</Badge>}
              </Group>
              <Group gap="md" wrap="nowrap">
                <Switch label="Copy to this account" {...form.getInputProps(`followers.${i}.enabled`, { type: 'checkbox' })} />
                <Tooltip label="Remove follower">
                  <ActionIcon variant="subtle" color="gray" aria-label={`Remove follower ${f.login}`} onClick={() => form.removeListItem('followers', i)}>
                    <IconTrash size={17} />
                  </ActionIcon>
                </Tooltip>
              </Group>
            </Group>
            {form.errors[`followers.${i}.login`] && (
              <Alert color="red" variant="light" mb="md">
                {form.errors[`followers.${i}.login`]}
              </Alert>
            )}

            <SimpleGrid cols={{ base: 1, sm: 2, lg: 3 }} spacing="md" verticalSpacing="md">
              <TextInput
                label="Name"
                description="Shown with the login across the app"
                placeholder="e.g. Funded 100k"
                maxLength={MAX_NAME}
                {...form.getInputProps(`followers.${i}.name`)}
              />
              <NumberInput
                label="Lot multiplier"
                description="Follower lots = master lots × this"
                min={0.01}
                step={0.1}
                decimalScale={3}
                suffix="×"
                {...form.getInputProps(`followers.${i}.multiplier`)}
              />
              <Stack gap={4}>
                <Text size="sm" fw={500}>
                  SL / TP
                </Text>
                <Text size="xs" c="dimmed">
                  {f.slTpMode === 'relative' ? 'Same distance from the follower’s own fill' : 'Same prices as the master'}
                </Text>
                <SegmentedControl
                  fullWidth
                  data={[
                    { value: 'relative', label: 'Relative' },
                    { value: 'absolute', label: 'Absolute' },
                  ]}
                  {...form.getInputProps(`followers.${i}.slTpMode`)}
                />
              </Stack>
              <NumberInput
                label="Max slippage (pips)"
                description="Skip a copy that would fill further away"
                min={0}
                step={0.5}
                decimalScale={1}
                placeholder="No limit"
                {...form.getInputProps(`followers.${i}.maxSlippage`)}
              />
              <NumberInput
                label="Missed trades within (pips)"
                description="Copy a trade made while offline only this close"
                min={0}
                step={0.5}
                decimalScale={1}
                placeholder="Always copy"
                {...form.getInputProps(`followers.${i}.missedMax`)}
              />
              <NumberInput
                label="Max lots per trade"
                description="Larger copies are reduced to this"
                min={0.01}
                step={0.1}
                decimalScale={2}
                placeholder="No cap"
                {...form.getInputProps(`followers.${i}.maxLots`)}
              />
              <TagsInput
                label="Only copy these symbols"
                description="Leave empty to copy every symbol"
                placeholder="All symbols"
                clearable
                {...form.getInputProps(`followers.${i}.symbols`)}
              />
            </SimpleGrid>

            <Text fw={600} size="sm" mt="xl" mb={2}>
              Loss limits (FTMO)
            </Text>
            <Text size="xs" c="dimmed" mb="sm">
              As FTMO: the daily limit is the balance at the start of the day ({ftmoResetLocalTime()} your time) minus a share of the account size, the max limit a fixed share below the
              account size. Leave the account size empty to use the account&apos;s first deposit. New trades stop being copied when equity gets within the
              buffer of a limit; closes and SL/TP changes still go through.
            </Text>
            <SimpleGrid cols={{ base: 1, sm: 2, lg: 5 }} spacing="md">
              <NumberInput label="Account size" min={1} step={1000} thousandSeparator="," placeholder="From first deposit" {...form.getInputProps(`followers.${i}.accountSize`)} />
              <NumberInput label="Daily loss limit" min={0} max={100} step={0.5} decimalScale={2} suffix=" %" placeholder="Off" {...form.getInputProps(`followers.${i}.dailyPct`)} />
              <NumberInput label="Max loss limit" min={0} max={100} step={0.5} decimalScale={2} suffix=" %" placeholder="Off" {...form.getInputProps(`followers.${i}.maxPct`)} />
              <NumberInput label="Safety buffer" min={0} step={0.25} decimalScale={2} suffix=" %" {...form.getInputProps(`followers.${i}.bufferPct`)} />
              <NumberInput label="Max open positions" min={1} step={1} allowDecimal={false} placeholder="No cap" {...form.getInputProps(`followers.${i}.maxPositions`)} />
            </SimpleGrid>
          </Card>
        ))}
      </Stack>
    </form>
  );
}
