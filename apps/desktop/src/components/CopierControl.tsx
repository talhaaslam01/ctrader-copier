import { Alert, Badge, Button, Card, Group, List, Modal, Stack, Text } from '@mantine/core';
import { useInterval } from '@mantine/hooks';
import { notifications } from '@mantine/notifications';
import { IconAlertOctagon, IconAlertTriangle, IconBolt, IconPlayerPlay, IconPlayerStop } from '@tabler/icons-react';
import { useEffect, useState } from 'react';
import { errorMessage } from '../api/backend';
import type { CopySet } from '../api/types';
import { accountText } from '../lib/accounts';
import { formatDuration, statusLook } from '../lib/format';
import { setLabel } from '../lib/sets';
import { useCopier } from '../state/CopierContext';
import { GoLiveModal } from './GoLiveModal';

/** Start/stop one copy set. Dry run is the normal start; live needs confirmation. */
export function CopierControl({ set }: { set: CopySet }) {
  const { overview, statusOf, snapshotOf, start, stop, panic, goLiveRequest, clearGoLiveRequest } = useCopier();
  const status = statusOf(set.master);
  const snapshot = snapshotOf(set.master);
  const [liveOpen, setLiveOpen] = useState(false);
  const [panicOpen, setPanicOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(Date.now());
  const ticker = useInterval(() => setNow(Date.now()), 1000);
  useEffect(() => {
    ticker.start();
    return ticker.stop;
  }, [ticker]);

  const settings = overview?.settings ?? null;
  const ready = !!settings && !!overview?.signedIn && overview.credentials.source !== 'none';
  const followers = set.followers.filter((f) => f.enabled).length;
  // "Go live…" from the tray ends up here, behind the same confirmation.
  const canGoLive = ready && followers > 0 && status.state === 'stopped';
  useEffect(() => {
    if (goLiveRequest !== set.master || !overview) return;
    if (canGoLive) setLiveOpen(true);
    clearGoLiveRequest();
  }, [goLiveRequest, set.master, overview, canGoLive, clearGoLiveRequest]);
  const look = statusLook(status);
  const running = status.state === 'running';
  const title = running ? (status.mode === 'live' ? 'Live copying' : 'Dry run') : look.label;

  const run = async (fn: () => Promise<void>, failure = 'Could not start the copier') => {
    setBusy(true);
    try {
      await fn();
    } catch (e) {
      notifications.show({ color: 'red', title: failure, message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  const enabled = set.followers.filter((f) => f.enabled).map((f) => accountText(settings, f.login));
  const shown = enabled.length > 3 ? `${enabled.slice(0, 3).join(', ')} and ${enabled.length - 3} more` : enabled.join(', ');
  const detail = followers ? `${set.name?.trim() ? `Master ${accountText(settings, set.master)}, copying` : 'Copies'} to ${shown}.` : 'No follower is enabled.';

  return (
    <Card data-testid={`set-${set.master}`}>
      <Group justify="space-between" align="center" wrap="nowrap">
        <Stack gap={6}>
          <Group gap={10} wrap="nowrap">
            <Text c={look.color === 'gray' ? 'dimmed' : look.color} lh={0}>
              <span className={running ? 'dot dot-pulse' : 'dot'} style={{ width: 10, height: 10 }} />
            </Text>
            <Text fw={600} size="lg">
              {setLabel(settings, set)}
            </Text>
            <Badge color={look.color} variant={running ? 'light' : 'default'} data-testid={`state-${set.master}`}>
              {title}
            </Badge>
            {running && status.startedAtMs && (
              <Text size="sm" c="dimmed" className="tabular">
                {formatDuration(status.startedAtMs, now)}
              </Text>
            )}
          </Group>
          <Text size="sm" c="dimmed">
            {look.description} {detail}
          </Text>
          {running && snapshot.paused && (
            <Text size="sm" c="red" fw={500} data-testid="paused-note">
              Paused by the panic button: new trades are not copied. Stop and start this set to resume.
            </Text>
          )}
        </Stack>

        <Group gap="sm" wrap="nowrap">
          {status.state === 'stopped' ? (
            <>
              <Button variant="default" leftSection={<IconBolt size={16} />} onClick={() => setLiveOpen(true)} disabled={!ready || busy || followers === 0}>
                Go live…
              </Button>
              <Button leftSection={<IconPlayerPlay size={16} />} onClick={() => run(() => start(set.master, false))} loading={busy} disabled={!ready || followers === 0}>
                Start dry run
              </Button>
            </>
          ) : (
            <>
              {running && !snapshot.paused && (
                <Button color="red" variant="light" leftSection={<IconAlertOctagon size={16} />} onClick={() => setPanicOpen(true)}>
                  Panic
                </Button>
              )}
              {/* Stop also cancels a start; while stopping it shows progress and can't be pressed again. */}
              <Button
                variant="default"
                leftSection={<IconPlayerStop size={16} />}
                onClick={() => run(() => stop(set.master), 'Could not stop the copier')}
                loading={busy || status.state === 'stopping'}
                data-testid="stop-button"
              >
                Stop
              </Button>
            </>
          )}
        </Group>
      </Group>

      {status.error && status.state === 'stopped' && (
        <Alert mt="md" color="red" variant="light" icon={<IconAlertTriangle size={18} />} title="The last run ended with an error">
          {status.error}
        </Alert>
      )}

      <Modal opened={panicOpen} onClose={() => setPanicOpen(false)} title={<Text fw={600}>Close all copies?</Text>} centered radius="lg">
        <Stack>
          <List size="sm" spacing={4}>
            <List.Item>Every position this set opened on its followers is closed.</List.Item>
            <List.Item>Every pending order it placed on its followers is cancelled.</List.Item>
            <List.Item>No new trades are copied in this set until you stop and start it. Other sets keep running.</List.Item>
            <List.Item>Your own manual trades on the followers and the master are not touched.</List.Item>
          </List>
          {status.mode !== 'live' && (
            <Text size="sm" c="dimmed">
              The copier is in dry run, so this is simulated too.
            </Text>
          )}
          <Group justify="flex-end">
            <Button variant="default" onClick={() => setPanicOpen(false)}>
              Cancel
            </Button>
            <Button
              color="red"
              leftSection={<IconAlertOctagon size={16} />}
              onClick={async () => {
                setPanicOpen(false);
                await run(() => panic(set.master));
              }}
            >
              Close all copies
            </Button>
          </Group>
        </Stack>
      </Modal>

      <GoLiveModal
        opened={liveOpen}
        onClose={() => setLiveOpen(false)}
        masterLabel={accountText(settings, set.master)}
        followerCount={followers}
        onConfirm={() => start(set.master, true)}
      />
    </Card>
  );
}
