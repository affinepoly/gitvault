/**
 * Default avatar: a 5x5 horizontally symmetric identicon, rendered as SVG from a login or user id.
 * Deterministic: the same seed always gives the same bytes (see identicon.test.ts and the samples
 * written by `npm run assets` to public/brand/identicons/).
 *
 * Origin: the legacy frontend has no identicon code (avatars, including generated ones, came from
 * the server's avatar host), so this algorithm is our own, in the usual identicon layout:
 * a 32-bit FNV-1a hash of the seed; bits 0-14 switch on cells of the left three columns (mirrored
 * to the right), the hash modulo 360 is the hue. One-pixel margin, 7x7 viewBox, crisp edges.
 * Plain TypeScript with no imports, so Node can load it directly (type stripping).
 */

export function fnv1a(seed: string): number {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i++) h = Math.imul(h ^ seed.charCodeAt(i), 16777619) >>> 0;
  return h >>> 0;
}

/** The 5x5 grid of switched-on cells for a seed (row-major, true = filled). */
export function identiconCells(seed: string): boolean[][] {
  const h = fnv1a(seed);
  const rows: boolean[][] = [];
  for (let y = 0; y < 5; y++) {
    const row: boolean[] = [];
    for (let x = 0; x < 5; x++) {
      const col = x < 3 ? x : 4 - x;
      row.push(((h >> (y * 3 + col)) & 1) === 1);
    }
    rows.push(row);
  }
  return rows;
}

export function identiconHue(seed: string): number {
  return fnv1a(seed) % 360;
}

/** SVG markup of the identicon for `seed` (a login or a numeric user id as text). */
export function identiconSvg(seed: string): string {
  const cells = identiconCells(seed);
  let rects = '';
  cells.forEach((row, y) =>
    row.forEach((on, x) => {
      if (on) rects += `<rect x="${x + 1}" y="${y + 1}" width="1" height="1"/>`;
    }),
  );
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 7 7" shape-rendering="crispEdges">` +
    `<rect width="7" height="7" fill="#f0f0f0"/><g fill="hsl(${identiconHue(seed)} 55% 55%)">${rects}</g></svg>`
  );
}

/** The identicon as a `data:` URL, for `<img src>`. */
export const identiconDataUrl = (seed: string): string => `data:image/svg+xml,${encodeURIComponent(identiconSvg(seed))}`;
