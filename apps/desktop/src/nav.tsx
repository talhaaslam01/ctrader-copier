import { createContext, useCallback, useContext, useState } from 'react';

export type Page = 'dashboard' | 'followers' | 'positions' | 'history' | 'activity' | 'settings';

export const NavContext = createContext<(page: Page) => void>(() => {});

export function useNavigate() {
  return useContext(NavContext);
}

const MAX_VISITED = 50;

/** The open page and the ones visited before and after it, like a browser. */
export function usePageHistory(first: Page) {
  const [{ visited, at }, setState] = useState({ visited: [first], at: 0 });
  /** Opens a page; opening the current one again adds nothing. */
  const navigate = useCallback(
    (page: Page) =>
      setState((s) => {
        if (s.visited[s.at] === page) return s;
        const visited = [...s.visited.slice(0, s.at + 1), page].slice(-MAX_VISITED);
        return { visited, at: visited.length - 1 };
      }),
    [],
  );
  const back = useCallback(() => setState((s) => ({ ...s, at: Math.max(s.at - 1, 0) })), []);
  const forward = useCallback(() => setState((s) => ({ ...s, at: Math.min(s.at + 1, s.visited.length - 1) })), []);
  return { page: visited[at], navigate, back, forward, canGoBack: at > 0, canGoForward: at < visited.length - 1 };
}
