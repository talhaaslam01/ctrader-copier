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
  Title,
  Tooltip,
} from '@mantine/core';
import { useForm } from '@mantine/form';
import { notifications } from '@mantine/notifications';
import { IconDeviceFloppy, IconInfoCircle, IconPlus, IconTrash } from '@tabler/icons-react';
import { useEffect, useMemo } from 'react';
import { errorMessage } from '../api/backend';
import type { CopierSettings, SlTpMode } from '../api/types';
import { PageHeader } from '../components/PageHeader';
import { useCopier } from '../state/CopierContext';

interface FollowerForm {
  login: number;
  enabled: boolean;
  multiplier: number | string;
  slTpMode: SlTpMode;
  maxSlippage: number | string;
  maxLots: number | string;
  symbols: string[];
}

export interface FormValues {
  master: string | null;
  followers: FollowerForm[];
}

const blank = (v: number | string) => v === '' || v === null || v === undefined;

export function toFormValues(settings: CopierSettings | null): FormValues {
  if (settings) {
    return {
      master: String(settings.master),
      followers: settings.followers.map((f) => ({
        login: f.login,
        enabled: f.enabled,
        multiplier: f.multiplier,
        slTpMode: f.sl_tp_mode,
        maxSlippage: f.max_slippage_pips ?? '',
        maxLots: f.max_lots ?? '',
        symbols: f.symbols ?? [],
      })),
    };
  }
  return { master: null, followers: [] };
}

export function toSettings(values: FormValues): CopierSettings {
  return {
    master: Number(values.master),
    followers: values.followers.map((f) => ({
      login: f.login,
      enabled: f.enabled,
      multiplier: Number(f.multiplier),
      sl_tp_mode: f.slTpMode,
      max_slippage_pips: blank(f.maxSlippage) ? null : Number(f.maxSlippage),
      max_lots: blank(f.maxLots) ? null : Number(f.maxLots),
      symbols: f.symbols.length ? f.symbols.map((s) => s.trim().toUpperCase()).filter(Boolean) : null,
    })),
  };
}

function newFollower(login: number): FollowerForm {
  return { login, enabled: true, multiplier: 1, slTpMode: 'relative', maxSlippage: 3, maxLots: '', symbols: [] };
}

export function Followers() {
  const { overview, accounts, status, saveSettings } = useCopier();
  const settings = overview?.settings ?? null;
  const form = useForm<FormValues>({
    initialValues: toFormValues(settings),
    validate: {
      master: (v) => (v ? null : 'Choose the master account'),
      followers: {
        multiplier: (v) => (!blank(v) && Number(v) > 0 ? null : 'Must be greater than 0'),
        maxSlippage: (v) => (blank(v) || Number(v) >= 0 ? null : 'Cannot be negative'),
        maxLots: (v) => (blank(v) || Number(v) > 0 ? null : 'Must be greater than 0'),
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

  const accountLabel = (login: number) => {
    const a = accounts?.find((x) => x.login === login);
    return a ? `${login} · ${a.broker ?? 'cTrader'} · ${a.environment}` : String(login);
  };
  const masterOptions = useMemo(() => {
    const logins = new Set<number>([...(accounts ?? []).flatMap((a) => (a.login ? [a.login] : [])), ...(settings ? [settings.master] : [])]);
    return [...logins].sort().map((l) => ({ value: String(l), label: accountLabel(l) }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [accounts, settings]);
  const addable = (accounts ?? []).filter(
    (a) => a.login && String(a.login) !== form.values.master && !form.values.followers.some((f) => f.login === a.login),
  );

  const submit = form.onSubmit(async (values) => {
    if (values.followers.length === 0) {
      notifications.show({ color: 'red', title: 'Add a follower', message: 'At least one follower account is needed.' });
      return;
    }
    try {
      await saveSettings(toSettings(values));
      form.resetDirty();
      notifications.show({ color: 'teal', title: 'Settings saved', message: status.state === 'stopped' ? 'They apply the next time you start the copier.' : 'Restart the copier to apply them.' });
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
            <Button type="submit" leftSection={<IconDeviceFloppy size={18} />} disabled={!form.isDirty()}>
              Save
            </Button>
          </>
        }
      />
      <Stack gap="lg">
        {status.state !== 'stopped' && (
          <Alert variant="light" color="blue" icon={<IconInfoCircle />}>
            The copier is running. Saved changes take effect after you stop and start it again.
          </Alert>
        )}

        <Card>
          <Title order={4} mb={4}>
            Master account
          </Title>
          <Text size="sm" c="dimmed" mb="md">
            Trades placed on this account are copied to the followers below.
          </Text>
          <Select maw={420} data={masterOptions} placeholder="Choose an account" {...form.getInputProps('master')} allowDeselect={false} aria-label="Master account" />
        </Card>

        <Group justify="space-between">
          <Title order={4}>Followers</Title>
          <Menu position="bottom-end" disabled={addable.length === 0}>
            <Menu.Target>
              <Button variant="light" leftSection={<IconPlus size={16} />} disabled={addable.length === 0}>
                Add follower
              </Button>
            </Menu.Target>
            <Menu.Dropdown>
              {addable.map((a) => (
                <Menu.Item key={a.login} onClick={() => form.insertListItem('followers', newFollower(a.login!))}>
                  {accountLabel(a.login!)}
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
          <Card key={f.login} data-testid={`follower-${f.login}`} style={{ opacity: f.enabled ? 1 : 0.7 }}>
            <Group justify="space-between" mb="md">
              <Group gap="sm">
                <Text fw={700} fz="lg" className="tabular">
                  {f.login}
                </Text>
                <Text size="sm" c="dimmed">
                  {accountLabel(f.login).split(' · ').slice(1).join(' · ')}
                </Text>
                {!f.enabled && <Badge color="gray">Paused</Badge>}
                {form.errors[`followers.${i}.login`] && (
                  <Text c="red" size="sm">
                    {form.errors[`followers.${i}.login`]}
                  </Text>
                )}
              </Group>
              <Group gap="sm">
                <Switch label="Copy to this account" {...form.getInputProps(`followers.${i}.enabled`, { type: 'checkbox' })} />
                <Tooltip label="Remove follower">
                  <ActionIcon variant="subtle" color="red" aria-label={`Remove follower ${f.login}`} onClick={() => form.removeListItem('followers', i)}>
                    <IconTrash size={18} />
                  </ActionIcon>
                </Tooltip>
              </Group>
            </Group>

            <SimpleGrid cols={{ base: 1, sm: 2, lg: 4 }} spacing="md">
              <NumberInput
                label="Lot multiplier"
                description="Follower lots = master lots × this"
                min={0.01}
                step={0.1}
                decimalScale={3}
                suffix="×"
                {...form.getInputProps(`followers.${i}.multiplier`)}
              />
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
                label="Max lots per trade"
                description="Larger copies are reduced"
                min={0.01}
                step={0.1}
                decimalScale={2}
                placeholder="No cap"
                {...form.getInputProps(`followers.${i}.maxLots`)}
              />
              <div>
                <Text size="sm" fw={500}>
                  SL / TP
                </Text>
                <Text size="xs" c="dimmed" mb={6}>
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
              </div>
            </SimpleGrid>
            <TagsInput
              mt="md"
              label="Only copy these symbols"
              description="Leave empty to copy every symbol"
              placeholder="All symbols — type a symbol and press Enter"
              clearable
              {...form.getInputProps(`followers.${i}.symbols`)}
            />
          </Card>
        ))}
      </Stack>
    </form>
  );
}
