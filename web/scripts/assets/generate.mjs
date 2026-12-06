// `npm run assets`: (re)generate the brand assets in public/ from src/brand/ (see sources.mjs).
// `npm run assets -- --check` regenerates in memory and fails if any committed file differs.
// Rasters are rendered offline by Playwright's Chromium (no network); text in the social preview
// uses the system UI font stack, so its PNG is only byte-stable on machines with the same fonts.

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { ICO_SIZES, buildIco, rasterAssets, textAssets } from './sources.mjs';

const root = path.resolve(fileURLToPath(new URL('../..', import.meta.url)));
const outDir = path.join(root, 'public');
const check = process.argv.includes('--check');
const textOnly = process.argv.includes('--text-only');

async function renderRasters() {
  const { chromium } = await import('playwright');
  const browser = await chromium.launch();
  const page = await browser.newPage({ deviceScaleFactor: 1 });
  await page.route('**/*', (r) => (r.request().url().startsWith('data:') ? r.continue() : r.abort()));
  const out = {};
  for (const [file, { svg, width, height }] of Object.entries(rasterAssets())) {
    await page.setViewportSize({ width, height });
    const src = `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`;
    await page.setContent(`<!DOCTYPE html><html><body style="margin:0;background:transparent"><img src="${src}" width="${width}" height="${height}" style="display:block"></body></html>`);
    await page.waitForFunction(() => document.images[0]?.complete);
    out[file] = await page.screenshot({ omitBackground: true, clip: { x: 0, y: 0, width, height } });
  }
  await browser.close();
  return out;
}

const files = { ...textAssets() };
if (!textOnly) {
  const rasters = await renderRasters();
  Object.assign(files, rasters);
  const icoPngs = ICO_SIZES.map((size) => ({ size, data: rasters[`icons/icon-${size}.png`] }));
  files['favicon.ico'] = buildIco(icoPngs);
}

const differ = [];
for (const [rel, content] of Object.entries(files).sort(([a], [b]) => a.localeCompare(b))) {
  const target = path.join(outDir, rel);
  const bytes = Buffer.isBuffer(content) ? content : Buffer.from(content);
  const same = fs.existsSync(target) && fs.readFileSync(target).equals(bytes);
  if (check) {
    if (!same) differ.push(rel);
    continue;
  }
  if (!same) {
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, bytes);
    console.log(`wrote public/${rel}`);
  }
}
if (check) {
  if (differ.length) {
    console.error(`Out of date (run npm run assets): ${differ.map((f) => `public/${f}`).join(', ')}`);
    process.exit(1);
  }
  console.log(`All ${Object.keys(files).length} assets up to date.`);
}
