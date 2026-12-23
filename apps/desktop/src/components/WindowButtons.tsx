import { UnstyledButton } from '@mantine/core';
import { IconCopy, IconMinus, IconSquare, IconX } from '@tabler/icons-react';
import { useEffect, useState } from 'react';
import type { WindowControls } from '../api/backend';

/** Minimize, maximize and close, in the app's own title bar. */
export function WindowButtons({ controls }: { controls: WindowControls }) {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void controls.onMaximizedChange(setMaximized).then((unsubscribe) => {
      if (gone) unsubscribe();
      else stop = unsubscribe;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, [controls]);

  return (
    <div className="window-buttons">
      <UnstyledButton className="window-button" aria-label="Minimize" onClick={() => void controls.minimize()}>
        <IconMinus size={16} stroke={1.6} />
      </UnstyledButton>
      <UnstyledButton className="window-button" aria-label={maximized ? 'Restore' : 'Maximize'} onClick={() => void controls.toggleMaximize()}>
        {maximized ? <IconCopy size={14} stroke={1.6} style={{ transform: 'scaleX(-1)' }} /> : <IconSquare size={13} stroke={1.8} />}
      </UnstyledButton>
      <UnstyledButton className="window-button window-button-close" aria-label="Close" onClick={() => void controls.close()}>
        <IconX size={17} stroke={1.6} />
      </UnstyledButton>
    </div>
  );
}
