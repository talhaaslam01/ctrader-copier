import { Alert, Button, Card, Group, Stack, Text, ThemeIcon, Title } from '@mantine/core';
import { useInterval } from '@mantine/hooks';
import { notifications } from '@mantine/notifications';
import { IconAlertTriangle, IconBolt, IconFlask, IconPlayerPlay, IconPlayerStop, IconPower } from '@tabler/icons-react';
import { useEffect, useState } from 'react';
import { errorMessage } from '../api/backend';
import { formatDuration, statusLook } from '../lib/format';
import { useCopier } from '../state/CopierContext';
import { GoLiveModal } from './GoLiveModal';

/** Start/stop the copier. Dry run is the normal start; live needs confirmation. */
export function CopierControl() {
  const { status, overview, start, stop } = useCopier();
  const [liveOpen, setLiveOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(Date.now());
  const ticker = useInterval(() => setNow(Date.now()), 1000);
  useEffect(() => {
    ticker.start();
    return ticker.stop;
  }, [ticker]);

  const settings = overview?.settings ?? null;
  const ready = !!settings && !!overview?.signedIn && overview.credentials.source !== 'none';
  const followers = settings?.followers.filter((f) => f.enabled).length ?? 0;
  const look = statusLook(status);
  const live = status.state !== 'stopped' && status.mode === 'live';

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    try {
      await fn();
    } catch (e) {
      notifications.show({ color: 'red', title: 'Could not start the copier', message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Card>
      <Group justify="space-between" align="flex-start" wrap="nowrap">
        <Group gap="md" wrap="nowrap" align="flex-start">
          <ThemeIcon size={52} radius="md" variant="light" color={look.color}>
            {live ? <IconBolt size={28} /> : status.state === 'running' ? <IconFlask size={28} /> : <IconPower size={28} />}
          </ThemeIcon>
          <Stack gap={2}>
            <Text size="xs" c="dimmed" tt="uppercase" fw={600} lts={0.4}>
              Copier
            </Text>
            <Title order={3} c={status.state === 'stopped' ? undefined : look.color} data-testid="copier-state">
              {status.state === 'running' && status.mode === 'live' ? 'Live copying' : status.state === 'running' ? 'Dry run' : look.label}
            </Title>
            <Text size="sm" c="dimmed">
              {look.description}
              {status.state === 'running' && status.startedAtMs && ` Running for ${formatDuration(status.startedAtMs, now)}.`}
            </Text>
          </Stack>
        </Group>

        <Group gap="sm" wrap="nowrap">
          {status.state === 'stopped' ? (
            <>
              <Button
                leftSection={<IconPlayerPlay size={18} />}
                onClick={() => run(() => start(false))}
                loading={busy}
                disabled={!ready}
                color="violet"
              >
                Start dry run
              </Button>
              <Button variant="outline" color="red" leftSection={<IconBolt size={18} />} onClick={() => setLiveOpen(true)} disabled={!ready || busy}>
                Go live…
              </Button>
            </>
          ) : (
            <Button variant="default" leftSection={<IconPlayerStop size={18} />} onClick={() => run(stop)} loading={busy || status.state === 'starting'}>
              Stop
            </Button>
          )}
        </Group>
      </Group>

      {status.error && status.state === 'stopped' && (
        <Alert mt="md" color="red" variant="light" icon={<IconAlertTriangle />} title="Last run ended with an error">
          {status.error}
        </Alert>
      )}

      {settings && (
        <GoLiveModal
          opened={liveOpen}
          onClose={() => setLiveOpen(false)}
          masterLogin={settings.master}
          followerCount={followers}
          onConfirm={(login) => start(true, login)}
        />
      )}
    </Card>
  );
}
