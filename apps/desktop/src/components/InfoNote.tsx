import { Alert } from '@mantine/core';
import { IconInfoCircle } from '@tabler/icons-react';
import type { ReactNode } from 'react';

/** Quiet informational box: neutral background, blue icon. */
export function InfoNote({ title, children, mb }: { title?: ReactNode; children: ReactNode; mb?: string }) {
  return (
    <Alert
      variant="light"
      color="gray"
      title={title}
      mb={mb}
      icon={<IconInfoCircle size={18} color="var(--mantine-primary-color-filled)" />}
      styles={{ root: { border: '1px solid var(--mantine-color-default-border)' }, title: { color: 'var(--mantine-color-text)' } }}
    >
      {children}
    </Alert>
  );
}
