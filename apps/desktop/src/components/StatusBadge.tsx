import { Badge } from '@mantine/core';
import { useCopier } from '../state/CopierContext';

/** Copier state in the header, over every set: Stopped / Dry run / Live. */
export function StatusBadge() {
  const { summary } = useCopier();
  const running = summary.running > 0;
  const label =
    summary.live && summary.dryRun ? 'Live + dry run' : summary.live ? 'Live' : summary.dryRun ? 'Dry run' : summary.busy ? 'Working…' : 'Stopped';
  const color = summary.live ? 'green' : summary.dryRun ? 'amber' : summary.busy ? 'brand' : 'gray';
  const title = running ? `${summary.live} set(s) copying live, ${summary.dryRun} in dry run` : 'No copy set is running';
  return (
    <Badge
      size="lg"
      radius="xl"
      color={color}
      variant={running ? 'light' : 'default'}
      leftSection={<span className={running ? 'dot dot-pulse' : 'dot'} />}
      title={title}
      data-testid="status-badge"
    >
      {label}
      {summary.running > 1 ? ` · ${summary.running} sets` : ''}
    </Badge>
  );
}
