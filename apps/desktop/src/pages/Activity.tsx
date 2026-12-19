import { Card, Chip, Group, TextInput } from '@mantine/core';
import { IconSearch } from '@tabler/icons-react';
import { useMemo, useState } from 'react';
import { ActivityList } from '../components/ActivityList';
import { PageHeader } from '../components/PageHeader';
import { type ActivityKind, describeEvent } from '../lib/format';
import { useCopier } from '../state/CopierContext';

const FILTERS: { value: string; label: string; kinds: ActivityKind[] }[] = [
  { value: 'master', label: 'Master trades', kinds: ['master'] },
  { value: 'orders', label: 'Follower orders', kinds: ['dryRun', 'sent', 'filled'] },
  { value: 'notices', label: 'Skipped / adjusted', kinds: ['skipped', 'adjusted', 'info'] },
  { value: 'problems', label: 'Errors & warnings', kinds: ['failed', 'warning'] },
  { value: 'system', label: 'System', kinds: ['start'] },
];

export function Activity() {
  const { activity } = useCopier();
  const [filters, setFilters] = useState<string[]>(FILTERS.map((f) => f.value));
  const [query, setQuery] = useState('');

  const entries = useMemo(() => {
    const kinds = new Set(FILTERS.filter((f) => filters.includes(f.value)).flatMap((f) => f.kinds));
    const q = query.trim().toLowerCase();
    return activity.filter((e) => {
      const d = describeEvent(e);
      return kinds.has(d.kind) && (!q || d.text.toLowerCase().includes(q) || String(d.account ?? '').includes(q));
    });
  }, [activity, filters, query]);

  return (
    <>
      <PageHeader title="Activity" description={`Everything the copier did, newest first. ${entries.length} of ${activity.length} shown.`} />
      <Card padding="md">
        <Group justify="space-between" mb="md" wrap="wrap">
          <Chip.Group multiple value={filters} onChange={setFilters}>
            <Group gap="xs">
              {FILTERS.map((f) => (
                <Chip key={f.value} value={f.value} size="sm" variant="light">
                  {f.label}
                </Chip>
              ))}
            </Group>
          </Chip.Group>
          <TextInput
            leftSection={<IconSearch size={16} />}
            placeholder="Search symbol, account, text…"
            value={query}
            onChange={(e) => setQuery(e.currentTarget.value)}
            w={280}
            aria-label="Search activity"
          />
        </Group>
        <ActivityList entries={entries} height="calc(100vh - 270px)" />
      </Card>
    </>
  );
}
