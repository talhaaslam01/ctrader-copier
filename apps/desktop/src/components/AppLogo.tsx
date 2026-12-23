import { useId } from 'react';

/** The app icon (a trade and its copy a step behind), inline so it stays sharp. Same as src-tauri/app-icon.svg. */
export function AppLogo({ size = 28 }: { size?: number }) {
  const id = useId().replace(/:/g, '');
  return (
    <svg width={size} height={size} viewBox="0 0 1024 1024" aria-hidden="true">
      <defs>
        <linearGradient id={`${id}-bg`} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#2d2566" />
          <stop offset="1" stopColor="#110e24" />
        </linearGradient>
        <linearGradient id={`${id}-lead`} x1="0" y1="1" x2="1" y2="0">
          <stop offset="0" stopColor="#a9a2ff" />
          <stop offset="1" stopColor="#ebe8ff" />
        </linearGradient>
        <radialGradient id={`${id}-glow`} cx="0.72" cy="0.3" r="0.6">
          <stop offset="0" stopColor="#8f86ff" stopOpacity="0.35" />
          <stop offset="1" stopColor="#8f86ff" stopOpacity="0" />
        </radialGradient>
      </defs>
      <rect x="48" y="48" width="928" height="928" rx="224" fill={`url(#${id}-bg)`} />
      <rect x="48" y="48" width="928" height="928" rx="224" fill={`url(#${id}-glow)`} />
      <g transform="translate(20 -70)">
        <polyline points="226,794 404,616 524,716 684,556" fill="none" stroke="#ffc7a3" strokeWidth="58" strokeLinecap="round" strokeLinejoin="round" opacity="0.9" />
        <g fill="none" stroke={`url(#${id}-lead)`} strokeWidth="76" strokeLinecap="round" strokeLinejoin="round">
          <polyline points="226,690 404,512 524,612 756,380" />
          <polyline points="604,380 756,380 756,532" />
        </g>
      </g>
    </svg>
  );
}
