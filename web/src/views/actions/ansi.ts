/**
 * ANSI colours of a parsed log run → CSS, after the legacy `ansi-renderer.ts` (classes
 * `ansifg-<c>` / `ansibg-<c>` for the 16 palette colours, inline `rgb()` for 8-bit/24-bit colours).
 * Palette colours use the Primer `--color-ansi-*` tokens, so they follow the light/dark theme.
 * Only values produced by the parser's fixed tables or `r,g,b` digit triples are emitted: log
 * text can never inject CSS.
 */
import type { CSSProperties } from 'react';
import type { AnsiColor, AnsiTextStyle } from '../../legacy/workflow-run-logs/ansi-runs';

const PALETTE: Record<string, string> = {
  b: 'black',
  r: 'red',
  g: 'green',
  y: 'yellow',
  bl: 'blue',
  m: 'magenta',
  c: 'cyan',
  w: 'white',
  gr: 'gray',
};

const RGB = /^(\d{1,3}),(\d{1,3}),(\d{1,3})$/;

/** CSS colour of one parser colour value, or undefined when it is not one the parser emits. */
export function ansiColor(color: AnsiColor | undefined): string | undefined {
  if (!color) return undefined;
  if (color.kind === 'rgb') {
    const m = RGB.exec(color.value);
    if (!m) return undefined;
    const [r, g, b] = [m[1], m[2], m[3]].map(Number) as [number, number, number];
    return r <= 255 && g <= 255 && b <= 255 ? `rgb(${r}, ${g}, ${b})` : undefined;
  }
  const bright = color.value.endsWith('-br');
  const name = PALETTE[bright ? color.value.slice(0, -3) : color.value];
  if (!name) return undefined;
  // There is no bright gray token; bright gray is the bright white of the palette.
  if (name === 'gray' && bright) return 'var(--color-ansi-white-bright)';
  return `var(--color-ansi-${name}${bright ? '-bright' : ''})`;
}

/** Inline style of a styled run (colours only; bold/italic/underline use classes). */
export function ansiInlineStyle(style: AnsiTextStyle): CSSProperties | undefined {
  const color = ansiColor(style.foreground);
  const backgroundColor = ansiColor(style.background);
  if (!color && !backgroundColor) return undefined;
  return { color, backgroundColor };
}
