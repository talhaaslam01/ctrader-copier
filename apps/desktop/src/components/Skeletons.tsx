import { Card, Group, SimpleGrid, Skeleton, Stack } from '@mantine/core';

/** Placeholders shown while data loads, shaped like what replaces them. */

export function CardSkeleton({ lines = 3, height }: { lines?: number; height?: number }) {
  return (
    <Card h={height} data-testid="skeleton">
      <Skeleton height={14} width="35%" mb="md" radius="sm" />
      <Stack gap={10}>
        {Array.from({ length: lines }, (_, i) => (
          <Skeleton key={i} height={10} width={`${90 - i * 12}%`} radius="sm" />
        ))}
      </Stack>
    </Card>
  );
}

export function StatCardsSkeleton({ count = 4 }: { count?: number }) {
  return (
    <SimpleGrid cols={{ base: 2, md: count }} spacing="md">
      {Array.from({ length: count }, (_, i) => (
        <Card key={i} padding="md" data-testid="skeleton">
          <Skeleton height={10} width="55%" mb={12} radius="sm" />
          <Skeleton height={26} width="35%" mb={10} radius="sm" />
          <Skeleton height={9} width="65%" radius="sm" />
        </Card>
      ))}
    </SimpleGrid>
  );
}

export function AccountCardSkeleton() {
  return (
    <Card padding="md" data-testid="skeleton">
      <Group justify="space-between" mb="md">
        <Group gap="xs">
          <Skeleton height={20} width={64} radius="sm" />
          <Skeleton height={14} width={140} radius="sm" />
        </Group>
        <Skeleton height={20} width={90} radius="sm" />
      </Group>
      <Group justify="space-between" mb="lg">
        <Skeleton height={26} width="40%" radius="sm" />
        <Skeleton height={22} width="22%" radius="sm" />
      </Group>
      <SimpleGrid cols={2} spacing="lg">
        <Skeleton height={8} radius="xl" />
        <Skeleton height={8} radius="xl" />
      </SimpleGrid>
    </Card>
  );
}

export function TableSkeleton({ rows = 6 }: { rows?: number }) {
  return (
    <Card padding="md" data-testid="skeleton">
      <Stack gap={14}>
        {Array.from({ length: rows }, (_, i) => (
          <Group key={i} gap="md" wrap="nowrap">
            <Skeleton height={10} width="14%" radius="sm" />
            <Skeleton height={10} width="22%" radius="sm" />
            <Skeleton height={10} width="30%" radius="sm" />
            <Skeleton height={10} width="12%" radius="sm" />
          </Group>
        ))}
      </Stack>
    </Card>
  );
}
