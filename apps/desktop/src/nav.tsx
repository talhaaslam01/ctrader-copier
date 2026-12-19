import { createContext, useContext } from 'react';

export type Page = 'dashboard' | 'followers' | 'positions' | 'activity' | 'settings';

export const NavContext = createContext<(page: Page) => void>(() => {});

export function useNavigate() {
  return useContext(NavContext);
}
