import { Alert, Button, Group, List, Modal, Stack, Text } from '@mantine/core';
import { IconAlertTriangle, IconBolt } from '@tabler/icons-react';
import { useState } from 'react';
import { errorMessage } from '../api/backend';

interface Props {
  opened: boolean;
  onClose(): void;
  /** How to show the set's master (name and login). */
  masterLabel: string;
  followerCount: number;
  onConfirm(): Promise<void>;
}

/** Live copying starts only from this explicit confirmation. */
export function GoLiveModal({ opened, onClose, masterLabel, followerCount, onConfirm }: Props) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const close = () => {
    setError(null);
    onClose();
  };

  const confirm = async () => {
    setBusy(true);
    setError(null);
    try {
      await onConfirm();
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal opened={opened} onClose={close} title={<Text fw={600}>Start live copying?</Text>} centered size="lg" radius="lg">
      <Stack>
        <Alert color="red" variant="light" icon={<IconAlertTriangle size={18} />} title="Real orders will be sent">
          <List size="sm" spacing={4}>
            <List.Item>
              Every trade on master <b>{masterLabel}</b> is copied to {followerCount} follower account{followerCount === 1 ? '' : 's'}.
            </List.Item>
            <List.Item>Closes, partial closes and SL/TP changes are mirrored too.</List.Item>
            <List.Item>You can stop at any time; positions already opened stay open.</List.Item>
          </List>
        </Alert>
        {error && (
          <Text c="red" size="sm">
            {error}
          </Text>
        )}
        <Group justify="flex-end">
          <Button variant="default" onClick={close} data-autofocus>
            Cancel
          </Button>
          <Button color="red" leftSection={<IconBolt size={16} />} loading={busy} onClick={confirm}>
            Start live copying
          </Button>
        </Group>
      </Stack>
    </Modal>
  );
}
