/**
 * Hex colour parsing for LabelToken, standing in for the two `color2k`
 * functions the legacy component used (`parseToRgba`, `parseToHsla`).
 * Accepts `#rgb`, `#rrggbb` and `#rrggbbaa`; anything else parses as grey.
 */
export function parseToRgba(color: string): [number, number, number, number] {
  let h = color.trim().replace(/^#/, '');
  if (h.length === 3) h = h.replace(/./g, (c) => c + c);
  if (!/^[0-9a-f]{6}([0-9a-f]{2})?$/i.test(h)) return [153, 153, 153, 1];
  const n = (i: number) => parseInt(h.slice(i, i + 2), 16);
  return [n(0), n(2), n(4), h.length === 8 ? n(6) / 255 : 1];
}

/** Hue in degrees, saturation and lightness in 0..1, alpha. */
export function parseToHsla(color: string): [number, number, number, number] {
  const [r8, g8, b8, a] = parseToRgba(color);
  const r = r8 / 255;
  const g = g8 / 255;
  const b = b8 / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l, a];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  const h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [h * 60, s, l, a];
}

/**
 * A label colour as `#rrggbb` (`#rgb` and `#rrggbbaa` accepted, `#` optional), or `fallback` when
 * it is not a hex colour. Primer's IssueLabelToken throws on colours it cannot parse, so labels
 * with a malformed colour from the API render in a neutral grey instead.
 */
export function safeHexColor(color: unknown, fallback = '#999999'): string {
  if (typeof color !== 'string') return fallback;
  const h = color.trim().replace(/^#/, '');
  return /^([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(h) ? `#${h}` : fallback;
}
