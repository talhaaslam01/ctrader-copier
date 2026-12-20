import { Alert, Button, Card, Group, Stack, Text, Title } from '@mantine/core';
import { useInterval } from '@mantine/hooks';
import { notifications } from '@mantine/notifications';
import { IconAlertTriangle, IconBolt, IconPlayerPlay, IconPlayerStop } from '@tabler/icons-react';
import { useEffect, useState } from 'react';
import { errorMessage } from '../api/backend';
import { accountText } from '../lib/accounts';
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
  const running = status.state === 'running';
  const title = running ? (status.mode === 'live' ? 'Live copying' : 'Dry run') : look.label;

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

  const detail = settings
    ? `Master ${accountText(settings, settings.master)} → ${followers} follower${followers === 1 ? '' : 's'}`
    : 'Choose a master and followers under Copy settings.';

  return (
    <Card>
      <Group justify="space-between" align="center" wrap="nowrap">
        <Stack gap={6}>
          <Group gap={10} wrap="nowrap">
            <Text c={look.color === 'gray' ? 'dimmed' : look.color} lh={0}>
              <span className={running ? 'dot dot-pulse' : 'dot'} style={{ width: 10, height: 10 }} />
            </Text>
            <Title order={3} data-testid="copier-state">
              {title}
            </Title>
            {running && status.startedAtMs && (
              <Text size="sm" c="dimmed" className="tabular">
                {formatDuration(status.startedAtMs, now)}
              </Text>
            )}
          </Group>
          <Text size="sm" c="dimmed">
            {look.description} {detail}
          </Text>
        </Stack>

        <Group gap="sm" wrap="nowrap">
          {status.state === 'stopped' ? (
            <>
              <Button variant="default" leftSection={<IconBolt size={16} />} onClick={() => setLiveOpen(true)} disabled={!ready || busy}>
                Go live…
              </Button>
              <Button leftSection={<IconPlayerPlay size={16} />} onClick={() => run(() => start(false))} loading={busy} disabled={!ready}>
                Start dry run
              </Button>
            </>
          ) : (
            <Button variant="default" leftSection={<IconPlayerStop size={16} />} onClick={() => run(stop)} loading={busy || status.state === 'starting'}>
              Stop
            </Button>
          )}
        </Group>
      </Group>

      {status.error && status.state === 'stopped' && (
        <Alert mt="md" color="red" variant="light" icon={<IconAlertTriangle size={18} />} title="The last run ended with an error">
          {status.error}
        </Alert>
      )}

      {settings && (
        <GoLiveModal
          opened={liveOpen}
          onClose={() => setLiveOpen(false)}
          masterLogin={settings.master}
          masterLabel={accountText(settings, settings.master)}
          followerCount={followers}
          onConfirm={(login) => start(true, login)}
        />
      )}
    </Card>
  );
}
