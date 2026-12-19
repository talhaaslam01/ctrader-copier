import { Badge, Group, ScrollArea, Table, Text } from '@mantine/core';
import type { ActivityEntry } from '../api/types';
import { describeEvent, formatTime } from '../lib/format';

/** Newest-first activity table. */
export function ActivityList({ entries, limit, height }: { entries: ActivityEntry[]; limit?: number; height?: number | string }) {
  const rows = [...entries].reverse().slice(0, limit ?? entries.length);
  if (rows.length === 0) {
    return (
      <Text c="dimmed" size="sm" ta="center" py="xl">
        No activity yet. Start the copier to see what it does.
      </Text>
    );
  }
  const table = (
    <Table verticalSpacing={8} highlightOnHover stickyHeader={!!height}>
      <Table.Thead>
        <Table.Tr>
          <Table.Th w={90}>Time</Table.Th>
          <Table.Th w={110}>Type</Table.Th>
          <Table.Th w={100}>Account</Table.Th>
          <Table.Th>Details</Table.Th>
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
                <Badge color={d.color} size="sm" fullWidth>
                  {d.label}
                </Badge>
              </Table.Td>
              <Table.Td>
                <Text size="sm" className="tabular">
                  {d.account ?? (d.kind === 'master' ? 'master' : '')}
                </Text>
              </Table.Td>
              <Table.Td>
                <Group gap={6} wrap="nowrap">
                  <Text size="sm">{d.text}</Text>
                </Group>
              </Table.Td>
            </Table.Tr>
          );
        })}
      </Table.Tbody>
    </Table>
  );
  return height ? <ScrollArea h={height}>{table}</ScrollArea> : table;
}
