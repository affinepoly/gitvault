#!/usr/bin/env node
// Capture every view against a live API, in light and dark, at desktop width.
//
//   SHOT_TOKEN="$(cat /path/to/token)" npm run screenshots
//
// Env:
//   SHOT_TOKEN     token used on the sign-in form (optional; without it only public data shows)
//   GITVAULT_UPSTREAM  API base, default http://127.0.0.1:8080 (proxied as /api like `npm run dev`)
//   SHOT_REPO          owner/name to capture, default dev/hello
//   SHOT_DIR           output folder, default screenshots/ (gitignored)
//   SHOT_LABEL         optional subfolder, e.g. "before" / "after"
//   SHOT_WIDTH         viewport width, default 1280
// The token is only typed into the page; it is never written to disk.
import { mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { build, preview } from 'vite';
import { chromium } from 'playwright';

const root = path.resolve(fileURLToPath(new URL('..', import.meta.url)));
const token = process.env.SHOT_TOKEN?.trim() ?? '';
const repo = process.env.SHOT_REPO ?? 'dev/hello';
const width = Number(process.env.SHOT_WIDTH ?? 1280);
const outDir = path.resolve(root, process.env.SHOT_DIR ?? 'screenshots', process.env.SHOT_LABEL ?? '');

const views = [
  ['home', '/'],
  ['repo-code', `/${repo}`],
  ['tree', `/${repo}/tree/main`],
  ['file-view', `/${repo}/blob/main/README.md`],
  ['branches', `/${repo}/branches`],
  ['refs', `/${repo}/refs`],
  ['compare', `/${repo}/compare/main...main`],
  ['releases', `/${repo}/releases`],
];

// Build once and serve dist/ with the same /api proxy as `npm run preview` (stable, no dep pre-bundling reloads).
const configFile = path.join(root, 'vite.config.ts');
await build({ root, configFile, logLevel: 'warn' });
const server = await preview({ root, configFile, logLevel: 'warn', preview: { port: 0, strictPort: false } });
const addr = server.httpServer?.address();
const port = typeof addr === 'object' && addr ? addr.port : 4173;
const base = `http://127.0.0.1:${port}/`;
await mkdir(outDir, { recursive: true });

const browser = await chromium.launch();
const problems = [];
try {
  for (const scheme of ['light', 'dark']) {
    const ctx = await browser.newContext({ viewport: { width, height: 900 }, colorScheme: scheme, deviceScaleFactor: 1 });
    const page = await ctx.newPage();
    page.on('pageerror', (e) => problems.push(`[${scheme}] page error: ${e.message}`));
    page.on('console', (m) => m.type() === 'error' && problems.push(`[${scheme}] console: ${m.text()}`));

    await page.goto(`${base}login`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#root > *');
    await page.waitForLoadState('networkidle');
    await page.screenshot({ path: path.join(outDir, `signin-${scheme}.png`), fullPage: true });
    if (token) {
      await page.locator('input[type=password]').fill(token);
      await page.locator('form button[type=submit]').click();
    }

    for (const [name, hash] of views) {
      await page.goto(`${base}${hash.replace(/^\//, '')}`, { waitUntil: 'domcontentloaded' });
      await page.waitForLoadState('networkidle');
      // Let lazy panes and async data settle.
      await page.waitForFunction(() => !document.querySelector('[aria-busy="true"]'), null, { timeout: 5000 }).catch(() => {});
      await page.waitForTimeout(200);
      await page.screenshot({ path: path.join(outDir, `${name}-${scheme}.png`), fullPage: true });
    }
    await ctx.close();
  }
} finally {
  await browser.close();
  await new Promise((r) => server.httpServer.close(r));
}
console.log(`Screenshots written to ${outDir}`);
if (problems.length) console.log(`Browser problems:\n  ${[...new Set(problems)].join('\n  ')}`);
