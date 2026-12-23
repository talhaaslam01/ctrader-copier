import {
  ActionIcon,
  Badge,
  Button,
  Card,
  Group,
  Menu,
  Modal,
  NumberInput,
  SegmentedControl,
  Select,
  SimpleGrid,
  Stack,
  Switch,
  Table,
  TagsInput,
  Text,
  TextInput,
  Title,
  Tooltip,
} from '@mantine/core';
import { useForm, type UseFormReturnType } from '@mantine/form';
import { notifications } from '@mantine/notifications';
import { IconAdjustmentsHorizontal, IconDeviceFloppy, IconPlus, IconTrash } from '@tabler/icons-react';
import { useEffect, useMemo, useState } from 'react';
import { errorMessage } from '../api/backend';
import type { AccountSummary, CopierSettings, SlTpMode } from '../api/types';
import { InfoNote } from '../components/InfoNote';
import { PageHeader } from '../components/PageHeader';
import { CardSkeleton } from '../components/Skeletons';
import { AccountOption } from '../lib/accounts';
import { ftmoResetLocalTime } from '../lib/format';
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

interface SetForm {
  /** Stable React key (the master can change while editing). */
  key: string;
  name: string;
  master: string | null;
  masterName: string;
  followers: FollowerForm[];
}

export interface FormValues {
  sets: SetForm[];
  /** Names of accounts not in any set (kept as they are). */
  otherNames: Record<string, string>;
}

const blank = (v: number | string) => v === '' || v === null || v === undefined;
let nextKey = 1;
const newKey = () => `set-${nextKey++}`;

export function toFormValues(settings: CopierSettings | null): FormValues {
  if (!settings) return { sets: [], otherNames: {} };
  const names = settings.names ?? {};
  const shown = new Set(settings.sets.flatMap((s) => [s.master, ...s.followers.map((f) => f.login)]).map(String));
  return {
    sets: settings.sets.map((set) => ({
      key: newKey(),
      name: set.name ?? '',
      master: String(set.master),
      masterName: names[String(set.master)] ?? '',
      followers: set.followers.map((f) => ({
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
  for (const set of values.sets) {
    if (set.master) setName(set.master, set.masterName);
    set.followers.forEach((f) => setName(f.login, f.name));
  }
  return {
    sets: values.sets.map((set) => ({
      name: set.name.trim() || null,
      master: Number(set.master),
      followers: set.followers.map((f) => ({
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

/** The settings not shown in the table, in a few words. */
export function followerSummary(f: FollowerForm): string {
  return [
    blank(f.maxSlippage) ? 'any slippage' : `≤ ${f.maxSlippage} pips slippage`,
    blank(f.dailyPct) ? 'no daily limit' : `daily ${f.dailyPct}%`,
    blank(f.maxPct) ? 'no max limit' : `max ${f.maxPct}%`,
    blank(f.maxLots) ? null : `≤ ${f.maxLots} lots`,
    blank(f.maxPositions) ? null : `≤ ${f.maxPositions} positions`,
    f.symbols.length ? `${f.symbols.length} symbol${f.symbols.length > 1 ? 's' : ''}` : null,
  ]
    .filter(Boolean)
    .join(' · ');
}

const nameRule = (v: string) => (v.trim().length > MAX_NAME ? `At most ${MAX_NAME} characters` : null);
const positive = (v: number | string) => (!blank(v) && Number(v) > 0 ? null : 'Must be greater than 0');

type Form = UseFormReturnType<FormValues>;

/** Every follower setting, edited in a dialog; changes are saved with the page. */
function FollowerDialog({ form, path, onClose }: { form: Form; path: string | null; onClose(): void }) {
  const f = path ? getAt(form.values, path) : null;
  return (
    <Modal opened={!!path} onClose={onClose} title={<Text fw={600}>Follower settings</Text>} size="xl" radius="lg" centered>
      {path && f && (
        <Stack gap="lg">
          <Text size="sm" c="dimmed">
            Account <b className="tabular">{f.login}</b>. Changes are kept when you close this dialog and saved with the page.
          </Text>
          <div>
            <Text fw={600} size="sm" mb="xs">
              General
            </Text>
            <SimpleGrid cols={{ base: 1, sm: 3 }} spacing="md">
              <TextInput label="Name" description="Shown with the login across the app" placeholder="e.g. Funded 100k" maxLength={MAX_NAME} {...form.getInputProps(`${path}.name`)} />
              <NumberInput label="Lot multiplier" description="Follower lots = master lots × this" min={0.01} step={0.1} decimalScale={3} suffix="×" {...form.getInputProps(`${path}.multiplier`)} />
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
                  {...form.getInputProps(`${path}.slTpMode`)}
                />
              </Stack>
            </SimpleGrid>
          </div>
          <div>
            <Text fw={600} size="sm" mb="xs">
              Execution
            </Text>
            <SimpleGrid cols={{ base: 1, sm: 2 }} spacing="md">
              <NumberInput
                label="Max slippage (pips)"
                description="Skip a copy that would fill further away"
                min={0}
                step={0.5}
                decimalScale={1}
                placeholder="No limit"
                {...form.getInputProps(`${path}.maxSlippage`)}
              />
              <NumberInput
                label="Missed trades within (pips)"
                description="Copy a trade made while offline only this close"
                min={0}
                step={0.5}
                decimalScale={1}
                placeholder="Always copy"
                {...form.getInputProps(`${path}.missedMax`)}
              />
              <NumberInput label="Max lots per trade" description="Larger copies are reduced to this" min={0.01} step={0.1} decimalScale={2} placeholder="No cap" {...form.getInputProps(`${path}.maxLots`)} />
              <TagsInput label="Only copy these symbols" description="Leave empty to copy every symbol" placeholder="All symbols" clearable {...form.getInputProps(`${path}.symbols`)} />
            </SimpleGrid>
          </div>
          <div>
            <Text fw={600} size="sm" mb={2}>
              Loss limits (FTMO)
            </Text>
            <Text size="xs" c="dimmed" mb="sm">
              As FTMO: the daily limit is the balance at the start of the day ({ftmoResetLocalTime()} your time) minus a share of the account size; the max limit a
              fixed share below the account size. Leave the account size empty to use the account&apos;s first deposit. New trades stop being copied within the
              buffer of a limit; closes and SL/TP changes still go through.
            </Text>
            <SimpleGrid cols={{ base: 1, sm: 3 }} spacing="md">
              <NumberInput label="Account size" min={1} step={1000} thousandSeparator="," placeholder="From first deposit" {...form.getInputProps(`${path}.accountSize`)} />
              <NumberInput label="Daily loss limit" min={0} max={100} step={0.5} decimalScale={2} suffix=" %" placeholder="Off" {...form.getInputProps(`${path}.dailyPct`)} />
              <NumberInput label="Max loss limit" min={0} max={100} step={0.5} decimalScale={2} suffix=" %" placeholder="Off" {...form.getInputProps(`${path}.maxPct`)} />
              <NumberInput label="Safety buffer" min={0} step={0.25} decimalScale={2} suffix=" %" {...form.getInputProps(`${path}.bufferPct`)} />
              <NumberInput label="Max open positions" min={1} step={1} allowDecimal={false} placeholder="No cap" {...form.getInputProps(`${path}.maxPositions`)} />
            </SimpleGrid>
          </div>
          <Group justify="flex-end">
            <Button onClick={onClose}>Done</Button>
          </Group>
        </Stack>
      )}
    </Modal>
  );
}

function getAt(values: FormValues, path: string): FollowerForm | null {
  const m = path.match(/^sets\.(\d+)\.followers\.(\d+)$/);
  return m ? (values.sets[Number(m[1])]?.followers[Number(m[2])] ?? null) : null;
}

function SetCard({
  form,
  index,
  byLogin,
  used,
  knownName,
  running,
  onEdit,
}: {
  form: Form;
  index: number;
  byLogin: Map<number, AccountSummary>;
  /** Logins in any set (they can't be added again). */
  used: Set<number>;
  knownName(login: number): string;
  running: boolean;
  onEdit(path: string): void;
}) {
  const set = form.values.sets[index];
  const path = `sets.${index}`;
  const free = [...byLogin.values()].filter((a) => a.login != null && !used.has(a.login));
  const masterOptions = [...new Set([...(set.master ? [Number(set.master)] : []), ...free.map((a) => a.login!)])].sort().map((l) => {
    const name = knownName(l);
    return { value: String(l), label: name ? `${name} · ${l}` : String(l) };
  });
  const followerErrors = Object.keys(form.errors).filter((k) => k.startsWith(`${path}.followers.`));

  return (
    <Card data-testid={`set-form-${index}`}>
      <Group justify="space-between" align="flex-start" mb="md" wrap="nowrap">
        <Group gap="sm">
          <Title order={4}>{set.name.trim() || (set.master ? knownName(Number(set.master)) || `Master ${set.master}` : 'New copy set')}</Title>
          {running && <Badge color="amber">Running · changes apply after a restart</Badge>}
        </Group>
        <Tooltip label="Remove this copy set">
          <ActionIcon variant="subtle" color="gray" aria-label={`Remove copy set ${index + 1}`} onClick={() => form.removeListItem('sets', index)} disabled={running}>
            <IconTrash size={17} />
          </ActionIcon>
        </Tooltip>
      </Group>

      <SimpleGrid cols={{ base: 1, md: 3 }} spacing="md" mb="lg">
        <Select
          label="Master account"
          description="Its trades are copied to the followers below"
          data={masterOptions}
          placeholder="Choose an account"
          searchable
          nothingFoundMessage="No free account"
          allowDeselect={false}
          maxDropdownHeight={320}
          {...form.getInputProps(`${path}.master`)}
          onChange={(value) => {
            form.setFieldValue(`${path}.master`, value);
            form.setFieldValue(`${path}.masterName`, value ? knownName(Number(value)) : '');
          }}
          renderOption={({ option }) => {
            const a = byLogin.get(Number(option.value));
            return a ? <AccountOption account={a} name={knownName(a.login!) || null} /> : <Text size="sm">{option.label}</Text>;
          }}
          comboboxProps={{ width: 460, position: 'bottom-start' }}
        />
        <TextInput label="Master name" description="Shown with the login across the app" placeholder="e.g. FTMO 10k Challenge" maxLength={MAX_NAME} {...form.getInputProps(`${path}.masterName`)} />
        <TextInput label="Set name" description="Optional, e.g. “Challenges”" placeholder="Uses the master's name" maxLength={MAX_NAME} {...form.getInputProps(`${path}.name`)} />
      </SimpleGrid>

      <Group justify="space-between" mb="xs">
        <Text fw={600} size="sm">
          Followers
        </Text>
        <Menu position="bottom-end" width={440} disabled={free.length === 0}>
          <Menu.Target>
            <Button variant="default" size="xs" leftSection={<IconPlus size={14} />} disabled={free.length === 0}>
              Add follower
            </Button>
          </Menu.Target>
          <Menu.Dropdown>
            {free
              .filter((a) => String(a.login) !== set.master)
              .map((a) => (
                <Menu.Item key={a.login} onClick={() => form.insertListItem(`${path}.followers`, newFollower(a.login!, knownName(a.login!)))}>
                  <AccountOption account={a} name={knownName(a.login!) || null} />
                </Menu.Item>
              ))}
          </Menu.Dropdown>
        </Menu>
      </Group>

      {set.followers.length === 0 ? (
        <Text c="dimmed" size="sm">
          No followers yet. Use “Add follower” to choose accounts that copy this master.
        </Text>
      ) : (
        <Table layout="fixed" verticalSpacing={8} style={{ borderTop: '1px solid var(--mantine-color-default-border)' }}>
          <Table.Thead>
            <Table.Tr>
              <Table.Th w="24%">
                <Text className="eyebrow">Account</Text>
              </Table.Th>
              <Table.Th w={76}>
                <Text className="eyebrow">Copy</Text>
              </Table.Th>
              <Table.Th w={140}>
                <Text className="eyebrow">Lot multiplier</Text>
              </Table.Th>
              <Table.Th w={200}>
                <Text className="eyebrow">SL / TP</Text>
              </Table.Th>
              <Table.Th>
                <Text className="eyebrow">Other settings</Text>
              </Table.Th>
              <Table.Th w={92} />
            </Table.Tr>
          </Table.Thead>
          <Table.Tbody>
            {set.followers.map((f, j) => {
              const fpath = `${path}.followers.${j}`;
              return (
                <Table.Tr key={f.login} data-testid={`follower-${f.login}`}>
                  <Table.Td>
                    <Text size="sm" fw={500} truncate>
                      {f.name.trim() || (
                        <Text span c="dimmed" size="sm">
                          Unnamed
                        </Text>
                      )}{' '}
                      <Text span c="dimmed" size="sm" className="tabular">
                        {f.login}
                      </Text>
                    </Text>
                  </Table.Td>
                  <Table.Td>
                    <Switch aria-label={`Copy to ${f.login}`} {...form.getInputProps(`${fpath}.enabled`, { type: 'checkbox' })} />
                  </Table.Td>
                  <Table.Td w={140}>
                    <NumberInput size="xs" aria-label={`Lot multiplier for ${f.login}`} min={0.01} step={0.1} decimalScale={3} suffix="×" {...form.getInputProps(`${fpath}.multiplier`)} />
                  </Table.Td>
                  <Table.Td w={190}>
                    <SegmentedControl
                      size="xs"
                      fullWidth
                      aria-label={`SL/TP mode for ${f.login}`}
                      data={[
                        { value: 'relative', label: 'Relative' },
                        { value: 'absolute', label: 'Absolute' },
                      ]}
                      {...form.getInputProps(`${fpath}.slTpMode`)}
                    />
                  </Table.Td>
                  <Table.Td>
                    <Text size="xs" c="dimmed">
                      {followerSummary(f)}
                    </Text>
                  </Table.Td>
                  <Table.Td w={96}>
                    <Group gap={4} wrap="nowrap" justify="flex-end">
                      <Tooltip label="All settings">
                        <ActionIcon variant="subtle" color="gray" aria-label={`Edit follower ${f.login}`} onClick={() => onEdit(fpath)}>
                          <IconAdjustmentsHorizontal size={17} />
                        </ActionIcon>
                      </Tooltip>
                      <Tooltip label="Remove follower">
                        <ActionIcon variant="subtle" color="gray" aria-label={`Remove follower ${f.login}`} onClick={() => form.removeListItem(`${path}.followers`, j)}>
                          <IconTrash size={17} />
                        </ActionIcon>
                      </Tooltip>
                    </Group>
                  </Table.Td>
                </Table.Tr>
              );
            })}
          </Table.Tbody>
        </Table>
      )}
      {followerErrors.length > 0 && (
        <Text c="red" size="sm" mt="sm">
          Some follower settings need fixing: {[...new Set(followerErrors.map((k) => form.errors[k]))].join('; ')}. Open “All settings” to correct them.
        </Text>
      )}
    </Card>
  );
}

export function Followers() {
  const { loaded, overview, accounts, statusOf, saveSettings } = useCopier();
  const settings = overview?.settings ?? null;
  const [editing, setEditing] = useState<string | null>(null);
  const form = useForm<FormValues>({
    initialValues: toFormValues(settings),
    validate: {
      sets: {
        master: (v, values) => {
          if (!v) return 'Choose the master account';
          const n = values.sets.filter((s) => s.master === v).length + values.sets.filter((s) => s.followers.some((f) => String(f.login) === v)).length;
          return n > 1 ? 'This account is already used in another set' : null;
        },
        masterName: nameRule,
        name: nameRule,
        followers: {
          name: nameRule,
          multiplier: positive,
          maxSlippage: (v) => (blank(v) || Number(v) >= 0 ? null : 'Cannot be negative'),
          missedMax: (v) => (blank(v) || Number(v) >= 0 ? null : 'Cannot be negative'),
          maxLots: (v) => (blank(v) || Number(v) > 0 ? null : 'Max lots must be greater than 0'),
          accountSize: (v) => (blank(v) || Number(v) > 0 ? null : 'Account size must be greater than 0'),
          dailyPct: (v) => (blank(v) || (Number(v) > 0 && Number(v) <= 100) ? null : 'Loss limits are between 0 and 100%'),
          maxPct: (v) => (blank(v) || (Number(v) > 0 && Number(v) <= 100) ? null : 'Loss limits are between 0 and 100%'),
          bufferPct: (v) => (blank(v) || Number(v) >= 0 ? null : 'The buffer cannot be negative'),
          maxPositions: (v) => (blank(v) || (Number.isInteger(Number(v)) && Number(v) >= 1) ? null : 'Max open positions is at least 1'),
        },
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
  const v = form.values;
  const used = new Set(v.sets.flatMap((s) => [...(s.master ? [Number(s.master)] : []), ...s.followers.map((f) => f.login)]));
  const knownName = (login: number) => {
    for (const s of v.sets) {
      if (s.master === String(login)) return s.masterName;
      const f = s.followers.find((x) => x.login === login);
      if (f) return f.name;
    }
    return v.otherNames[String(login)] ?? settings?.names?.[String(login)] ?? '';
  };
  const freeAccounts = [...byLogin.values()].filter((a) => a.login != null && !used.has(a.login));
  const anyRunning = v.sets.some((s) => s.master && statusOf(Number(s.master)).state !== 'stopped');

  const submit = form.onSubmit(
    async (values) => {
      const empty = values.sets.find((s) => s.followers.length === 0);
      if (empty) {
        notifications.show({ color: 'red', title: 'Add a follower', message: 'Every copy set needs at least one follower account.' });
        return;
      }
      try {
        await saveSettings(toSettings(values));
        form.resetDirty();
        notifications.show({
          color: 'green',
          title: 'Settings saved',
          message: anyRunning ? 'Running sets use them after you stop and start them again.' : 'They apply the next time you start a set.',
        });
      } catch (e) {
        notifications.show({ color: 'red', title: 'Could not save', message: errorMessage(e) });
      }
    },
    () => notifications.show({ color: 'red', title: 'Check the settings', message: 'Some fields need fixing before saving.' }),
  );

  if (!loaded) {
    return (
      <>
        <PageHeader title="Copy settings" description="Copy sets: a master, its followers, and how each follower copies." />
        <Stack gap="lg">
          <CardSkeleton lines={4} />
        </Stack>
      </>
    );
  }

  return (
    <form onSubmit={submit}>
      <PageHeader
        title="Copy settings"
        description="Copy sets: a master, its followers, and how each follower copies. An account can be in one set only."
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
        {anyRunning && <InfoNote>Some sets are running. Saved changes apply to a set after you stop and start it again.</InfoNote>}

        {v.sets.length === 0 && (
          <Card>
            <Text size="sm" c="dimmed">
              No copy sets yet. Add one, choose its master account and the followers that copy it.
            </Text>
          </Card>
        )}

        {v.sets.map((set, i) => (
          <SetCard
            key={set.key}
            form={form}
            index={i}
            byLogin={byLogin}
            used={used}
            knownName={knownName}
            running={!!set.master && settings?.sets.some((s) => String(s.master) === set.master) === true && statusOf(Number(set.master)).state !== 'stopped'}
            onEdit={setEditing}
          />
        ))}

        <Group>
          <Button
            variant="default"
            leftSection={<IconPlus size={16} />}
            disabled={freeAccounts.length < 2}
            onClick={() => form.insertListItem('sets', { key: newKey(), name: '', master: null, masterName: '', followers: [] } satisfies SetForm)}
          >
            Add copy set
          </Button>
          {freeAccounts.length < 2 && (
            <Text size="xs" c="dimmed">
              A new set needs two accounts that aren&apos;t in a set yet.
            </Text>
          )}
        </Group>
      </Stack>
      <FollowerDialog form={form} path={editing} onClose={() => setEditing(null)} />
    </form>
  );
}
