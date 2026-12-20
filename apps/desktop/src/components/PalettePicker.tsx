import { Group, SimpleGrid, Stack, Text, UnstyledButton, useComputedColorScheme } from '@mantine/core';
import { IconCircleCheckFilled } from '@tabler/icons-react';
import { PALETTES, paletteColors } from '../palettes';
import { usePalette } from '../state/palette';

/** Choose a color palette; each option previews its page, card, text and button colors. */
export function PalettePicker() {
  const { palette, setPalette } = usePalette();
  const scheme = useComputedColorScheme('dark');
  return (
    <SimpleGrid cols={{ base: 1, sm: 2 }} spacing="sm">
      {PALETTES.map((p) => {
        const c = paletteColors(p);
        const s = c[scheme];
        const active = p.id === palette.id;
        return (
          <UnstyledButton key={p.id} className="palette-option" data-active={active || undefined} aria-pressed={active} onClick={() => setPalette(p.id)} data-testid={`palette-${p.id}`}>
            <Group wrap="nowrap" gap="md" align="center">
              <div className="palette-preview" style={{ background: s.page, borderColor: s.border }}>
                <div className="palette-preview-card" style={{ background: s.card, borderColor: s.border }}>
                  <span style={{ width: 30, background: s.text }} />
                  <span style={{ width: 18, background: s.muted }} />
                </div>
                <div className="palette-preview-row">
                  <span className="palette-preview-button" style={{ background: c.solid }} />
                  <span className="palette-preview-dot" style={{ background: s.accentText }} />
                </div>
              </div>
              <Stack gap={2} style={{ flex: 1, minWidth: 0 }}>
                <Text fw={600} size="sm">
                  {p.name}
                </Text>
                <Text size="xs" c="dimmed">
                  {p.description}
                </Text>
              </Stack>
              {active && <IconCircleCheckFilled size={20} color="var(--mantine-primary-color-light-color)" aria-label="Selected" />}
            </Group>
          </UnstyledButton>
        );
      })}
    </SimpleGrid>
  );
}
