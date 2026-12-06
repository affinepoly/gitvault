// Brand assets: the committed files in public/ must be exactly what `npm run assets` generates,
// and the identicon generator must be deterministic. Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { IDENTICON_SAMPLES, textAssets } from './sources.mjs';
import { identiconCells, identiconHue, identiconSvg } from '../../src/brand/identicon.ts';

const web = path.resolve(fileURLToPath(new URL('../..', import.meta.url)));

test('committed SVG, manifest and identicon samples match the generator byte for byte', () => {
  for (const [rel, content] of Object.entries(textAssets())) {
    assert.equal(fs.readFileSync(path.join(web, 'public', rel), 'utf8'), content, `public/${rel} is stale: run npm run assets`);
  }
});

test('identicons are deterministic and mirrored', () => {
  assert.deepEqual(
    identiconCells('dev').map((r) => r.map((c) => (c ? '#' : '.')).join('')),
    ['..#..', '#####', '.###.', '##.##', '#...#'],
  );
  assert.equal(identiconHue('dev'), 116);
  assert.equal(identiconHue('1'), 4);
  for (const seed of IDENTICON_SAMPLES) {
    assert.equal(identiconSvg(seed), identiconSvg(seed));
    for (const row of identiconCells(seed)) assert.deepEqual(row, [...row].reverse());
  }
  assert.notEqual(identiconSvg('dev'), identiconSvg('octocat'));
});

// Regenerates every asset, rasters included, and compares bytes with the committed files.
// Needs Playwright's Chromium (`npx playwright install chromium`); skipped when it is missing.
let hasChromium = false;
try {
  const { chromium } = await import('playwright');
  hasChromium = fs.existsSync(chromium.executablePath());
} catch {
  hasChromium = false;
}
test.skipIf(!hasChromium)('regenerating all assets gives identical bytes', () => {
  execFileSync(process.execPath, [path.join(web, 'scripts/assets/generate.mjs'), '--check'], { cwd: web, stdio: 'pipe' });
}, 120_000);
