/** The GitVault mark (a vault door with a branch keyhole); also public/favicon.svg. Follows the text colour. */
export function GitVaultMark({ size = 32 }: { size?: number }) {
  return (
    <svg viewBox="0 0 32 32" width={size} height={size} aria-hidden="true" focusable="false" style={{ display: 'block' }}>
      <rect x="1" y="1" width="30" height="30" rx="8" fill="currentColor" />
      <g fill="none" stroke="var(--bgColor-inset, #fff)" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round">
        <circle cx="11" cy="9.5" r="2.6" />
        <circle cx="11" cy="22.5" r="2.6" />
        <circle cx="21" cy="12.5" r="2.6" />
        <path d="M11 12.1v7.8M21 15.1c0 3.9-4.5 4.4-8.2 6" />
      </g>
    </svg>
  );
}
