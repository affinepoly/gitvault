/**
 * GitVault brand source: the mark (a vault door with a branch "keyhole") and the wordmark,
 * defined as parameters and rendered to SVG strings. The app (src/shell/GitVaultMark.tsx) and the
 * asset generator (scripts/assets/generate.mjs, `npm run assets`) both draw from this file, so the
 * favicon set, manifest icons and preview image always match the logo in the UI.
 * Plain TypeScript with no imports, so Node can load it directly (type stripping).
 */

/** Geometry on a 32x32 grid. */
export const MARK = {
  viewBox: 32,
  door: { inset: 1, radius: 8 },
  stroke: 2.6,
  /** Branch glyph: two commits on the trunk, one on the branch, and the paths joining them. */
  circles: [
    { cx: 11, cy: 9.5, r: 2.6 },
    { cx: 11, cy: 22.5, r: 2.6 },
    { cx: 21, cy: 12.5, r: 2.6 },
  ],
  paths: ['M11 12.1v7.8', 'M21 15.1c0 3.9-4.5 4.4-8.2 6'],
} as const;

export interface Palette {
  door: string;
  glyph: string;
  /** Page background behind full-bleed icons (maskable, apple-touch, preview image). */
  background: string;
  text: string;
  muted: string;
}

/** Light and dark variants (values of the Primer `fgColor-default` / `bgColor-default` tokens). */
export const PALETTES: Record<'light' | 'dark', Palette> = {
  light: { door: '#1f2328', glyph: '#ffffff', background: '#ffffff', text: '#1f2328', muted: '#59636e' },
  dark: { door: '#f0f6fc', glyph: '#0d1117', background: '#0d1117', text: '#f0f6fc', muted: '#9198a1' },
};

export const BRAND_NAME = 'GitVault';
export const BRAND_FONT = "-apple-system, BlinkMacSystemFont, 'Segoe UI', 'Noto Sans', Helvetica, Arial, sans-serif";

const fmt = (n: number) => String(Math.round(n * 1000) / 1000);

/** Inner SVG markup of the mark on the 32-grid, with explicit colours. */
export function markShapes(door: string, glyph: string): string {
  const { inset, radius } = MARK.door;
  const size = MARK.viewBox - inset * 2;
  const circles = MARK.circles.map((c) => `<circle cx="${fmt(c.cx)}" cy="${fmt(c.cy)}" r="${fmt(c.r)}"/>`).join('');
  const paths = MARK.paths.map((d) => `<path d="${d}"/>`).join('');
  return (
    `<rect x="${inset}" y="${inset}" width="${size}" height="${size}" rx="${radius}" fill="${door}"/>` +
    `<g fill="none" stroke="${glyph}" stroke-width="${fmt(MARK.stroke)}" stroke-linecap="round" stroke-linejoin="round">${circles}${paths}</g>`
  );
}

/** Standalone mark SVG in one palette. */
export function markSvg(variant: 'light' | 'dark', size = 32): string {
  const p = PALETTES[variant];
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="${size}" height="${size}">${markShapes(p.door, p.glyph)}</svg>\n`;
}

/** Favicon SVG: light colours, switching to dark ones with `prefers-color-scheme`. */
export function faviconSvg(): string {
  const l = PALETTES.light;
  const d = PALETTES.dark;
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="32" height="32">` +
    `<style>.d{fill:${l.door}}.g{stroke:${l.glyph}}@media (prefers-color-scheme: dark){.d{fill:${d.door}}.g{stroke:${d.glyph}}}</style>` +
    markShapes('currentColor', 'currentColor')
      .replace('fill="currentColor"', 'class="d"')
      .replace('stroke="currentColor"', 'class="g"') +
    `</svg>\n`
  );
}

/**
 * Mark on a filled square for icons that must not be transparent.
 * `scale` is the share of the side the mark occupies (maskable icons keep it inside the 80% safe zone).
 */
export function filledIconSvg(variant: 'light' | 'dark', size: number, scale: number): string {
  const p = PALETTES[variant];
  const m = size * scale;
  const off = (size - m) / 2;
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${size} ${size}" width="${size}" height="${size}">` +
    `<rect width="${size}" height="${size}" fill="${p.background}"/>` +
    `<g transform="translate(${fmt(off)} ${fmt(off)}) scale(${fmt(m / 32)})">${markShapes(p.door, p.glyph)}</g></svg>\n`
  );
}

/** Wordmark: the mark followed by the name. Text is set in the system UI font stack. */
export function wordmarkSvg(variant: 'light' | 'dark', height = 32): string {
  const p = PALETTES[variant];
  const width = Math.round(height * 4.4);
  const s = height / 32;
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}" width="${width}" height="${height}">` +
    `<g transform="scale(${fmt(s)})">${markShapes(p.door, p.glyph)}</g>` +
    `<text x="${fmt(height * 1.3)}" y="${fmt(height * 0.72)}" font-family="${BRAND_FONT}" font-size="${fmt(height * 0.68)}" font-weight="600" fill="${p.text}">${BRAND_NAME}</text></svg>\n`
  );
}

/** Social preview (Open Graph) image, 1200x630. */
export function socialPreviewSvg(variant: 'light' | 'dark' = 'dark'): string {
  const p = PALETTES[variant];
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 630" width="1200" height="630">` +
    `<rect width="1200" height="630" fill="${p.background}"/>` +
    `<g transform="translate(120 175) scale(8.75)">${markShapes(p.door, p.glyph)}</g>` +
    `<text x="460" y="300" font-family="${BRAND_FONT}" font-size="96" font-weight="600" fill="${p.text}">${BRAND_NAME}</text>` +
    `<text x="462" y="380" font-family="${BRAND_FONT}" font-size="40" fill="${p.muted}">Self-hosted Git repositories</text>` +
    `</svg>\n`
  );
}
