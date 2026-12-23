import { createContext, useCallback, useContext, useState, type ReactNode } from 'react';
import { DEFAULT_PALETTE_ID, type Palette, paletteById } from '../palettes';

// v2: everyone starts on the new default palette once.
const STORAGE_KEY = 'copier.palette.v2';

interface PaletteContextValue {
  palette: Palette;
  setPalette(id: string): void;
}

const Ctx = createContext<PaletteContextValue>({ palette: paletteById(DEFAULT_PALETTE_ID), setPalette: () => {} });

function stored(): string | null {
  try {
    return window.localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

/** Holds the selected color palette and remembers it between runs. */
export function usePaletteState() {
  const [palette, setState] = useState<Palette>(() => paletteById(stored()));
  const setPalette = useCallback((id: string) => {
    const p = paletteById(id);
    setState(p);
    try {
      window.localStorage.setItem(STORAGE_KEY, p.id);
    } catch {
      // storage unavailable: keep the choice for this session only
    }
  }, []);
  return { palette, setPalette };
}

export function PaletteProvider({ value, children }: { value: PaletteContextValue; children: ReactNode }) {
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function usePalette(): PaletteContextValue {
  return useContext(Ctx);
}
