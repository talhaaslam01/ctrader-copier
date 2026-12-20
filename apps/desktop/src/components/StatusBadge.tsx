import { Badge } from '@mantine/core';
import { statusLook } from '../lib/format';
import { useCopier } from '../state/CopierContext';

/** Copier state in the header: Stopped / Dry run / Live. */
export function StatusBadge() {
  const { status } = useCopier();
  const look = statusLook(status);
  const running = status.state === 'running';
  return (
    <Badge
      size="lg"
      radius="xl"
      color={look.color}
      variant={running ? 'light' : 'default'}
      leftSection={<span className={running ? 'dot dot-pulse' : 'dot'} />}
      title={look.description}
      data-testid="status-badge"
    >
      {look.label}
    </Badge>
  );
}
