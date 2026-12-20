import { Alert, Button, Group, List, Modal, Stack, Text, TextInput } from '@mantine/core';
import { IconAlertTriangle, IconBolt } from '@tabler/icons-react';
import { useState } from 'react';
import { errorMessage } from '../api/backend';

interface Props {
  opened: boolean;
  onClose(): void;
  masterLogin: number;
  /** How to show the master (name and login), defaults to the login. */
  masterLabel?: string;
  followerCount: number;
  onConfirm(login: number): Promise<void>;
}

/** Live copying needs the master login typed back, so it can't start by accident. */
export function GoLiveModal({ opened, onClose, masterLogin, masterLabel, followerCount, onConfirm }: Props) {
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const matches = typed.trim() === String(masterLogin);

  const close = () => {
    setTyped('');
    setError(null);
    onClose();
  };

  const confirm = async () => {
    setBusy(true);
    setError(null);
    try {
      await onConfirm(Number(typed.trim()));
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal opened={opened} onClose={close} title={<Text fw={600}>Start live copying</Text>} centered size="lg" radius="lg">
      <Stack>
        <Alert color="red" variant="light" icon={<IconAlertTriangle size={18} />} title="Real orders will be sent">
          <List size="sm" spacing={4}>
            <List.Item>
              Every trade on master <b>{masterLabel ?? masterLogin}</b> is copied to {followerCount} follower account{followerCount === 1 ? '' : 's'}.
            </List.Item>
            <List.Item>Closes, partial closes and SL/TP changes are mirrored too.</List.Item>
            <List.Item>You can stop at any time; positions already opened stay open.</List.Item>
          </List>
        </Alert>
        <TextInput
          label="Type the master login to confirm"
          placeholder={String(masterLogin)}
          value={typed}
          onChange={(e) => setTyped(e.currentTarget.value)}
          onKeyDown={(e) => e.key === 'Enter' && matches && !busy && void confirm()}
          data-autofocus
          classNames={{ input: 'tabular' }}
        />
        {error && (
          <Text c="red" size="sm">
            {error}
          </Text>
        )}
        <Group justify="flex-end">
          <Button variant="default" onClick={close}>
            Cancel
          </Button>
          <Button color="red" leftSection={<IconBolt size={16} />} disabled={!matches} loading={busy} onClick={confirm}>
            Start live copying
          </Button>
        </Group>
      </Stack>
    </Modal>
  );
}
