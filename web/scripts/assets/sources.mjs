// Brand asset definitions for `npm run assets` (scripts/assets/generate.mjs).
// Every output is derived from src/brand/mark.ts (logo geometry and palettes) and
// src/brand/identicon.ts (default avatars); nothing here is drawn by hand.
// Node loads the .ts sources directly (type stripping), so the app and the generator share them.

import {
  BRAND_NAME,
  PALETTES,
  faviconSvg,
  filledIconSvg,
  markSvg,
  socialPreviewSvg,
  wordmarkSvg,
} from '../../src/brand/mark.ts';
import { identiconSvg } from '../../src/brand/identicon.ts';

/** Transparent PNG sizes of the mark (favicons, PWA icons, general use). */
export const PNG_SIZES = [16, 32, 48, 64, 128, 192, 256, 512];
/** Sizes packed into favicon.ico. */
export const ICO_SIZES = [16, 32, 48];
/** Seeds of the sample identicons (logins and a numeric user id), also checked by tests. */
export const IDENTICON_SAMPLES = ['dev', 'octocat', 'gitvault', '1', '42'];

/**
 * Text outputs: path under public/ -> file contents.
 * Favicon names follow the legacy convention (packages/favicon/favicon.ts): favicon.svg and
 * favicon-dark.svg, with PNG fallbacks of the same names.
 */
export function textAssets() {
  const files = {
    'favicon.svg': faviconSvg(),
    'favicon-dark.svg': markSvg('dark'),
    'brand/mark-light.svg': markSvg('light'),
    'brand/mark-dark.svg': markSvg('dark'),
    'brand/wordmark-light.svg': wordmarkSvg('light'),
    'brand/wordmark-dark.svg': wordmarkSvg('dark'),
    'brand/social-preview.svg': socialPreviewSvg('dark'),
    'site.webmanifest': manifest(),
  };
  for (const seed of IDENTICON_SAMPLES) files[`brand/identicons/${seed}.svg`] = identiconSvg(seed) + '\n';
  return files;
}

/** Raster outputs: path under public/ -> { svg, width, height } rendered by Chromium. */
export function rasterAssets() {
  const out = {};
  for (const s of PNG_SIZES) out[`icons/icon-${s}.png`] = { svg: markSvg('light', s), width: s, height: s };
  out['favicon.png'] = { svg: markSvg('light', 32), width: 32, height: 32 };
  out['favicon-dark.png'] = { svg: markSvg('dark', 32), width: 32, height: 32 };
  // iOS fills transparency with black and rounds corners itself: full-bleed light square.
  out['apple-touch-icon.png'] = { svg: filledIconSvg('light', 180, 0.75), width: 180, height: 180 };
  // Maskable icons keep the mark inside the central 80% safe zone.
  for (const s of [192, 512]) out[`icons/maskable-${s}.png`] = { svg: filledIconSvg('light', s, 0.6), width: s, height: s };
  out['og-image.png'] = { svg: socialPreviewSvg('dark'), width: 1200, height: 630 };
  return out;
}

function manifest() {
  const icons = [192, 512].map((s) => ({ src: `icons/icon-${s}.png`, sizes: `${s}x${s}`, type: 'image/png' }));
  for (const s of [192, 512]) icons.push({ src: `icons/maskable-${s}.png`, sizes: `${s}x${s}`, type: 'image/png', purpose: 'maskable' });
  const m = {
    name: BRAND_NAME,
    short_name: BRAND_NAME,
    start_url: './',
    display: 'standalone',
    background_color: PALETTES.light.background,
    theme_color: PALETTES.light.background,
    icons,
  };
  return JSON.stringify(m, null, 2) + '\n';
}

/** favicon.ico: an ICO container holding PNG images (supported by every current browser). */
export function buildIco(pngs) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(pngs.length, 4);
  const entries = [];
  let offset = 6 + 16 * pngs.length;
  for (const { size, data } of pngs) {
    const e = Buffer.alloc(16);
    e.writeUInt8(size >= 256 ? 0 : size, 0);
    e.writeUInt8(size >= 256 ? 0 : size, 1);
    e.writeUInt8(0, 2);
    e.writeUInt8(0, 3);
    e.writeUInt16LE(1, 4);
    e.writeUInt16LE(32, 6);
    e.writeUInt32LE(data.length, 8);
    e.writeUInt32LE(offset, 12);
    offset += data.length;
    entries.push(e);
  }
  return Buffer.concat([header, ...entries, ...pngs.map((p) => p.data)]);
}
