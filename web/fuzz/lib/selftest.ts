/**
 * Positive controls for the oracles: plant each kind of problem in a live page and check that the
 * session reports it. Run with `npm run fuzz -- --selftest` before trusting a clean run.
 */
import type { Browser } from 'playwright';
import { BASE } from './config.ts';
import { Session, type Kind } from './session.ts';

export async function selftest(browser: Browser, token: string): Promise<boolean> {
  const s = new Session(browser, token);
  await s.open();
  const html = (h: string) => (s: Session) => s.page.evaluate((h) => document.body.insertAdjacentHTML('beforeend', h), h);
  const cases: [Kind, string, (s: Session) => Promise<void>][] = [
    ['xss-exec', 'marker', html('<img src=x onerror="window.__fuzz_xss=1">')],
    ['xss-exec', 'dialog', (s) => s.page.evaluate(() => void setTimeout(() => alert('selftest'), 0))],
    ['xss-dom', 'on* attribute', html('<span onclick="x()">x</span>')],
    ['xss-dom', 'javascript: href', html('<a href=" JavaScript:void(0)">x</a>')],
    ['external-request', 'external image', html('<img src="https://example.invalid/x.png">')],
    ['token-leak', 'token in a non-API url', (s) => s.page.evaluate((t) => void fetch(`/static?t=${t}`).catch(() => {}), s.token)],
    ['pageerror', 'uncaught error', (s) => s.page.evaluate(() => void setTimeout(() => {
      throw new Error('selftest');
    }, 0))],
    ['console-error', 'console.error', (s) => s.page.evaluate(() => console.error('selftest console error'))],
    ['request-loop', 'request loop', (s) => s.page.evaluate(() => {
      for (let i = 0; i < 15; i++) void fetch('/api/selftest-loop').catch(() => {});
    })],
    ['overflow-390', 'overflow', async (s) => {
      await s.resize(390);
      await html('<div style="width:900px;height:4px">wide</div>')(s);
    }],
    ['white-page', 'blank', (s) => s.page.evaluate(() => {
      document.body.innerHTML = '<div id="root"></div>';
    })],
  ];
  let ok = true;
  for (const [kind, what, plant] of cases) {
    await s.page.goto(`${BASE}/`, { waitUntil: 'domcontentloaded' });
    await s.resize(1280);
    await s.settle(400);
    s.findings = [];
    await plant(s);
    await s.page.waitForTimeout(600);
    await s.page.waitForFunction(() => (window as unknown as Record<string, unknown>).__fuzz_xss !== undefined, null, { timeout: 2000 }).catch(() => {});
    await s.check();
    const hit = s.findings.some((f) => f.kind === kind);
    ok &&= hit;
    console.log(`  ${hit ? 'ok  ' : 'MISS'} ${kind} (${what})${hit ? '' : `: got ${s.findings.map((f) => f.kind).join(', ') || 'nothing'}`}`);
  }
  await s.close();
  return ok;
}
