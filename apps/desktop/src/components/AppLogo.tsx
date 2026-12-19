/** The app icon (two stacked cards with a trend line), inline so it themes cleanly. */
export function AppLogo({ size = 28 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 1024 1024" aria-hidden="true">
      <defs>
        <linearGradient id="logo-bg" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#0f766e" />
          <stop offset="1" stopColor="#0e3b53" />
        </linearGradient>
      </defs>
      <rect x="48" y="48" width="928" height="928" rx="208" fill="url(#logo-bg)" />
      <rect x="250" y="230" width="430" height="430" rx="70" fill="none" stroke="#99f6e4" strokeWidth="44" opacity="0.55" />
      <rect x="344" y="364" width="430" height="430" rx="70" fill="#0b2b3a" stroke="#5eead4" strokeWidth="44" />
      <polyline points="414,690 512,590 584,640 700,500" fill="none" stroke="#f0fdfa" strokeWidth="46" strokeLinecap="round" strokeLinejoin="round" />
      <circle cx="700" cy="500" r="30" fill="#f0fdfa" />
    </svg>
  );
}
