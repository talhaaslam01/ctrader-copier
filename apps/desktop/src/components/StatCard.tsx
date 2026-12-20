import { Group, Paper, Text } from '@mantine/core';
import type { ReactNode } from 'react';

export function StatCard({ label, value, hint, icon }: { label: string; value: ReactNode; hint?: ReactNode; icon: ReactNode }) {
  return (
    <Paper withBorder p="md">
      <Group justify="space-between" align="center" wrap="nowrap" mb={6}>
        <Text className="eyebrow">{label}</Text>
        <Text c="dimmed" lh={0}>
          {icon}
        </Text>
      </Group>
      <Text fw={600} fz={24} className="tabular" lh={1.2}>
        {value}
      </Text>
      {hint && (
        <Text size="xs" c="dimmed" mt={2}>
          {hint}
        </Text>
      )}
    </Paper>
  );
}
