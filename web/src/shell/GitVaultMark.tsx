import { MARK } from '../brand/mark';

/**
 * The GitVault mark from the brand source (src/brand/mark.ts, also used for the favicon set).
 * The door follows the text colour and the glyph the header background, so it fits both themes.
 */
export function GitVaultMark({ size = 32 }: { size?: number }) {
  const { inset, radius } = MARK.door;
  return (
    <svg viewBox={`0 0 ${MARK.viewBox} ${MARK.viewBox}`} width={size} height={size} aria-hidden="true" focusable="false" style={{ display: 'block' }}>
      <rect x={inset} y={inset} width={MARK.viewBox - inset * 2} height={MARK.viewBox - inset * 2} rx={radius} fill="currentColor" />
      <g fill="none" stroke="var(--bgColor-inset, #fff)" strokeWidth={MARK.stroke} strokeLinecap="round" strokeLinejoin="round">
        {MARK.circles.map((c) => (
          <circle key={`${c.cx},${c.cy}`} cx={c.cx} cy={c.cy} r={c.r} />
        ))}
        {MARK.paths.map((d) => (
          <path key={d} d={d} />
        ))}
      </g>
    </svg>
  );
}
