/**
 * Configuration and the single URL helper. The app is moving from hash routes (`/#/dev/hello`)
 * to real paths (`/dev/hello`); every URL the fuzzer opens goes through `appUrl`, and the mode is
 * detected from the running build (or forced with FUZZ_ROUTING=hash|path).
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import type { Browser } from 'playwright';

export const BASE = (process.env.FUZZ_BASE ?? `http://127.0.0.1:${process.env.FUZZ_WEB_PORT ?? '8196'}`).replace(/\/+$/, '');
export const OUT_ROOT = process.env.FUZZ_OUT ?? '/work/.build-cache/uifuzz';
export const OWNER = process.env.FUZZ_OWNER ?? 'dev';
export const REPO = process.env.FUZZ_REPO ?? 'hello';
export const ORG = process.env.FUZZ_ORG ?? 'devorg';
export const PR = Number(process.env.FUZZ_PR ?? 3);
export const ISSUE = Number(process.env.FUZZ_ISSUE ?? 1);

/** The shared dev instance must never be fuzzed. */
const SHARED = [/172\.17\.0\.5:8137/, /127\.0\.0\.1:8080\b/, /localhost:8080\b/, /:8137\b/, /:8138\b/];
export function assertIsolated(): void {
  if (SHARED.some((r) => r.test(BASE)) && process.env.FUZZ_I_KNOW_THIS_IS_SHARED !== '1') {
    throw new Error(`refusing to fuzz ${BASE}: that is the shared dev instance; start an isolated one (web/fuzz/instance.sh)`);
  }
}

export function tokenFile(): string {
  if (process.env.FUZZ_TOKEN_FILE) return process.env.FUZZ_TOKEN_FILE;
  throw new Error('FUZZ_TOKEN_FILE is not set (instance.sh prints the path)');
}
export function readToken(): string {
  return readFileSync(tokenFile(), 'utf8').trim();
}

export type Routing = 'hash' | 'path';
// main uses browser-history routing (`/dev/hello`, sign-in at `/login`); hash is kept for old builds.
let routing: Routing = (process.env.FUZZ_ROUTING as Routing | undefined) ?? 'path';
export function routingMode(): Routing {
  return routing;
}

/** Absolute URL of an app route like `/dev/hello/issues?q=x#frag`. */
export function appUrl(route: string): string {
  const r = route.startsWith('/') ? route : `/${route}`;
  return routing === 'hash' ? `${BASE}/#${r}` : `${BASE}${r}`;
}

/** App route of an absolute URL (inverse of appUrl), or null when it is not on BASE. */
export function routeOf(url: string): string | null {
  if (!url.startsWith(BASE)) return null;
  const rest = url.slice(BASE.length) || '/';
  if (routing === 'hash') {
    const i = rest.indexOf('#');
    return i >= 0 ? rest.slice(i + 1) || '/' : '/';
  }
  return rest;
}

/** Route with ids, numbers, shas and fuzz strings replaced, for signatures. */
export function routeTemplate(route: string | null): string {
  if (route == null) return '(external)';
  const [p] = route.split(/[?#]/);
  return (
    (p ?? '/')
      .split('/')
      .map((seg, i) => {
        if (!seg) return seg;
        let s = seg;
        try {
          s = decodeURIComponent(seg);
        } catch {
          return ':bad';
        }
        if (/^\d+$/.test(s)) return ':n';
        if (/^-\d+$/.test(s)) return ':neg';
        if (/^[0-9a-f]{7,40}$/.test(s)) return ':sha';
        if (i <= 2 && [OWNER, REPO, ORG].includes(s)) return s;
        if (s.length > 24 || /[^\w.-]/.test(s)) return ':x';
        return s;
      })
      .join('/') || '/'
  );
}

/**
 * Detect hash vs path routing from the built app: open `/login` without a hash. A path-routed
 * build shows the sign-in form there; a hash-routed one renders its `#/` route instead.
 */
export async function detectRouting(browser: Browser): Promise<Routing> {
  if (process.env.FUZZ_ROUTING === 'hash' || process.env.FUZZ_ROUTING === 'path') {
    routing = process.env.FUZZ_ROUTING;
    return routing;
  }
  const ctx = await browser.newContext();
  try {
    const page = await ctx.newPage();
    await page.goto(`${BASE}/login`, { waitUntil: 'domcontentloaded' });
    const form = await page
      .getByLabel('Personal access token')
      .waitFor({ state: 'visible', timeout: 6000 })
      .then(() => true)
      .catch(() => false);
    const hash = await page.evaluate(() => location.hash);
    routing = form && !hash.startsWith('#/') ? 'path' : 'hash';
  } finally {
    await ctx.close();
  }
  return routing;
}

export function outDir(...parts: string[]): string {
  return path.join(OUT_ROOT, ...parts);
}
