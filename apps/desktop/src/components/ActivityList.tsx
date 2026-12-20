import { Group, ScrollArea, Table, Text } from '@mantine/core';
import type { ActivityEntry } from '../api/types';
import { AccountName } from '../lib/accounts';
import { describeEvent, formatTime } from '../lib/format';

/** Newest-first activity table with a colored dot per type. */
export function ActivityList({ entries, limit, height }: { entries: ActivityEntry[]; limit?: number; height?: number | string }) {
  const rows = [...entries].reverse().slice(0, limit ?? entries.length);
  if (rows.length === 0) {
    return (
      <Text c="dimmed" size="sm" ta="center" py={40}>
        No activity yet. Start the copier to see what it does.
      </Text>
    );
  }
  const table = (
    <Table highlightOnHover stickyHeader={!!height} verticalSpacing={10}>
      <Table.Thead>
        <Table.Tr>
          <Table.Th w={84}>
            <Text className="eyebrow">Time</Text>
          </Table.Th>
          <Table.Th w={112}>
            <Text className="eyebrow">Type</Text>
          </Table.Th>
          <Table.Th w={190}>
            <Text className="eyebrow">Account</Text>
          </Table.Th>
          <Table.Th>
            <Text className="eyebrow">Details</Text>
          </Table.Th>
        </Table.Tr>
      </Table.Thead>
      <Table.Tbody>
        {rows.map((e) => {
          const d = describeEvent(e);
          return (
            <Table.Tr key={e.id} data-kind={d.kind}>
              <Table.Td>
                <Text size="sm" c="dimmed" className="tabular">
                  {formatTime(e.timeMs)}
                </Text>
              </Table.Td>
              <Table.Td>
                <Group gap={8} wrap="nowrap">
                  <Text c={d.color === 'gray' ? 'dimmed' : d.color} lh={0}>
                    <span className="dot" />
                  </Text>
                  <Text size="sm" fw={500}>
                    {d.label}
                  </Text>
                </Group>
              </Table.Td>
              <Table.Td>{d.account != null ? <AccountName login={d.account} /> : <Text size="sm" c="dimmed">{d.kind === 'master' ? 'Master' : '—'}</Text>}</Table.Td>
              <Table.Td>
                <Text size="sm">{d.text}</Text>
              </Table.Td>
            </Table.Tr>
          );
        })}
      </Table.Tbody>
    </Table>
  );
  return height ? <ScrollArea h={height}>{table}</ScrollArea> : table;
}
