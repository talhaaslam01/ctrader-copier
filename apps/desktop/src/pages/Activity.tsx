import { Card, Chip, Group, TextInput } from '@mantine/core';
import { IconSearch } from '@tabler/icons-react';
import { useMemo, useState } from 'react';
import { ActivityList } from '../components/ActivityList';
import { PageHeader } from '../components/PageHeader';
import { useAccountNames } from '../lib/accounts';
import { type ActivityKind, describeEvent } from '../lib/format';
import { useCopier } from '../state/CopierContext';

const FILTERS: { value: string; label: string; kinds: ActivityKind[] }[] = [
  { value: 'master', label: 'Master trades', kinds: ['master'] },
  { value: 'orders', label: 'Follower orders', kinds: ['dryRun', 'sent', 'filled'] },
  { value: 'notices', label: 'Skipped & adjusted', kinds: ['skipped', 'adjusted', 'info'] },
  { value: 'problems', label: 'Errors & warnings', kinds: ['failed', 'warning'] },
  { value: 'system', label: 'System & connection', kinds: ['start', 'connection'] },
];

export function Activity() {
  const { activity } = useCopier();
  const names = useAccountNames();
  const [filters, setFilters] = useState<string[]>(FILTERS.map((f) => f.value));
  const [query, setQuery] = useState('');

  const entries = useMemo(() => {
    const kinds = new Set(FILTERS.filter((f) => filters.includes(f.value)).flatMap((f) => f.kinds));
    const q = query.trim().toLowerCase();
    return activity.filter((e) => {
      const d = describeEvent(e);
      const account = d.account != null ? names.text(d.account).toLowerCase() : '';
      return kinds.has(d.kind) && (!q || d.text.toLowerCase().includes(q) || account.includes(q));
    });
  }, [activity, filters, query, names]);

  return (
    <>
      <PageHeader title="Activity" description={`Everything the copier did, newest first · ${entries.length} of ${activity.length} shown`} />
      <Card padding={0}>
        <Group justify="space-between" p="md" wrap="wrap" style={{ borderBottom: '1px solid var(--mantine-color-default-border)' }}>
          <Chip.Group multiple value={filters} onChange={setFilters}>
            <Group gap={6}>
              {FILTERS.map((f) => (
                <Chip key={f.value} value={f.value} size="xs" variant="outline" radius="sm">
                  {f.label}
                </Chip>
              ))}
            </Group>
          </Chip.Group>
          <TextInput
            leftSection={<IconSearch size={15} />}
            placeholder="Search symbol, account, text…"
            value={query}
            onChange={(e) => setQuery(e.currentTarget.value)}
            w={280}
            size="sm"
            aria-label="Search activity"
          />
        </Group>
        <ActivityList entries={entries} height="calc(100vh - 250px)" />
      </Card>
    </>
  );
}
