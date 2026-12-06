/**
 * Shared harness for the end-to-end pass: configuration, a signed-in page with diagnostics
 * (console errors, page errors, failed and 4xx/5xx requests, broken images, "not available yet"
 * panels), steps that record a failure and let the flow go on, and screenshots.
 *
 * Plain Node (type stripping) on the `playwright` library: `@playwright/test` is not in the
 * lockfile. The token is read from a file and only typed into the sign-in form; it is scrubbed
 * from everything the run writes.
 */
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { chromium, type Browser, type BrowserContext, type CDPSession, type Locator, type Page, type Response } from 'playwright';

export const BASE = (process.env.GITVAULT_E2E_BASE ?? 'http://172.17.0.5:8137').replace(/\/+$/, '');
export const TOKEN_FILE = process.env.GITVAULT_E2E_TOKEN_FILE ?? '/work/dev-token.txt';
/** Unique suffix for names created by this run (issues, branches, hooks, secrets). */
export const RUN_ID = new Date().toISOString().replace(/\D/g, '').slice(4, 14);
/** Output folder of this run (screenshots, report.md, report.json): `<GITVAULT_E2E_OUT>/run-<RUN_ID>`. */
export const OUT = path.join(process.env.GITVAULT_E2E_OUT ?? '/work/.build-cache/e2e', `run-${RUN_ID}`);
export const OWNER = process.env.GITVAULT_E2E_OWNER ?? 'dev';
export const REPO = process.env.GITVAULT_E2E_REPO ?? 'hello';
export const ORG = process.env.GITVAULT_E2E_ORG ?? 'devorg';
export const SLUG = `${OWNER}/${REPO}`;
export function readToken(): string {
  return readFileSync(TOKEN_FILE, 'utf8').trim();
}

export type Kind = 'fail' | 'console' | 'pageerror' | 'request' | 'image' | 'unavailable' | 'note';
export interface Problem {
  flow: string;
  step: string;
  kind: Kind;
  detail: string;
  url?: string;
  screenshot?: string;
}
export interface StepResult {
  flow: string;
  step: string;
  ok: boolean;
  ms: number;
  error?: string;
  screenshot?: string;
}

const escapeRe = (t: string) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** Collects everything one run sees, and writes report.json / report.md under OUT. */
export class Recorder {
  problems: Problem[] = [];
  steps: StepResult[] = [];
  flow = '';
  step = '';
  private shot = 0;
  private scrub: RegExp | null = null;
  constructor(token: string) {
    if (token) this.scrub = new RegExp(escapeRe(token), 'g');
    mkdirSync(OUT, { recursive: true });
  }
  clean(s: string): string {
    return this.scrub ? s.replace(this.scrub, '<token>') : s;
  }
  add(p: Omit<Problem, 'flow' | 'step'>) {
    const item: Problem = { flow: this.flow, step: this.step, ...p, detail: this.clean(p.detail) };
    const key = `${item.flow}|${item.kind}|${item.detail}`;
    if (this.problems.some((x) => `${x.flow}|${x.kind}|${x.detail}` === key)) return;
    this.problems.push(item);
  }
  note(detail: string) {
    this.add({ kind: 'note', detail });
  }
  async screenshot(page: Page, name: string, fullPage = true): Promise<string> {
    this.shot += 1;
    const file = path.join(OUT, `${String(this.shot).padStart(3, '0')}-${this.flow}-${name}`.replace(/[^\w.-]+/g, '_').slice(0, 120) + '.png');
    await page.screenshot({ path: file, fullPage }).catch(() => {});
    return file;
  }
  write() {
    writeFileSync(path.join(OUT, 'report.json'), JSON.stringify({ base: BASE, steps: this.steps, problems: this.problems }, null, 2));
    const cell = (s: string, n: number) => s.replace(/\|/g, '\\|').replace(/\n/g, ' ').slice(0, n);
    const failed = this.steps.filter((s) => !s.ok);
    const lines = [`# GitVault e2e run against ${BASE}`, '', `Steps: ${this.steps.length}, failed: ${failed.length}, problems: ${this.problems.length}`, ''];
    lines.push('## Steps', '', '| Flow | Step | Result | Note |', '| --- | --- | --- | --- |');
    for (const s of this.steps) lines.push(`| ${s.flow} | ${s.step} | ${s.ok ? 'ok' : 'FAIL'} | ${cell(s.error ?? '', 300)} ${s.screenshot ? path.basename(s.screenshot) : ''} |`);
    lines.push('', '## Problems', '', '| Flow | Step | Kind | Detail | Screenshot |', '| --- | --- | --- | --- | --- |');
    for (const p of this.problems) lines.push(`| ${p.flow} | ${p.step} | ${p.kind} | ${cell(p.detail, 400)} | ${p.screenshot ? path.basename(p.screenshot) : ''} |`);
    writeFileSync(path.join(OUT, 'report.md'), lines.join('\n') + '\n');
  }
}

/** Request noise that is not a problem. */
const IGNORE_REQUEST = [/\/favicon/, /hot-update/];

export interface ContextOptions {
  colorScheme?: 'light' | 'dark';
  width?: number;
  height?: number;
}

export class Session {
  browser!: Browser;
  ctx: BrowserContext | null = null;
  page!: Page;
  /** Hosts the page contacted (for the port-forward check). */
  hosts = new Set<string>();
  /** URLs (patterns) whose 4xx/5xx the current step expects; reported as notes. */
  expect4xx: RegExp[] = [];
  /** Every API response seen: method, path, status (for checks like "was this request made"). */
  responses: { method: string; path: string; status: number }[] = [];
  readonly rec: Recorder;
  base: string;
  constructor(rec: Recorder, base = BASE) {
    this.rec = rec;
    this.base = base;
  }

  async open(opts: ContextOptions = {}) {
    this.browser = await chromium.launch();
    await this.newContext(opts);
  }

  async newContext(opts: ContextOptions = {}) {
    if (this.ctx) await this.ctx.close();
    this.ctx = await this.browser.newContext({
      viewport: { width: opts.width ?? 1280, height: opts.height ?? 900 },
      colorScheme: opts.colorScheme ?? 'light',
      deviceScaleFactor: 1,
    });
    this.page = await this.ctx.newPage();
    this.page.setDefaultTimeout(8_000);
    this.attach(this.page);
    // The API answers GETs with `Cache-Control: private, max-age=60` and the app's fetch does not
    // revalidate, so reloads can show minute-old data (reported by flow 3). The HTTP cache is off for
    // the other checks unless GITVAULT_E2E_HTTP_CACHE=1.
    if (process.env.GITVAULT_E2E_HTTP_CACHE !== '1') await this.setHttpCache(false);
  }

  private cdp: { page: Page; session: CDPSession } | null = null;
  /** Turn Chromium's HTTP cache on or off for the current page (one CDP session per page). */
  async setHttpCache(enabled: boolean) {
    if (this.cdp?.page !== this.page) {
      const session = await this.page.context().newCDPSession(this.page);
      await session.send('Network.enable');
      this.cdp = { page: this.page, session };
    }
    await this.cdp.session.send('Network.setCacheDisabled', { cacheDisabled: !enabled });
  }

  private attach(page: Page) {
    page.on('pageerror', (e) => this.rec.add({ kind: 'pageerror', detail: e.message, url: page.url() }));
    page.on('console', (m) => {
      if (m.type() !== 'error') return;
      const text = m.text();
      // Each failed fetch also logs "Failed to load resource"; the response listener reports it with more detail.
      if (/Failed to load resource/.test(text)) return;
      this.rec.add({ kind: 'console', detail: text.slice(0, 500), url: page.url() });
    });
    page.on('request', (r) => {
      try {
        this.hosts.add(new URL(r.url()).host);
      } catch {
        /* data: and blob: urls */
      }
    });
    page.on('requestfailed', (r) => {
      const err = r.failure()?.errorText ?? '';
      if (/ERR_ABORTED/.test(err)) return;
      if (IGNORE_REQUEST.some((x) => x.test(r.url()))) return;
      this.rec.add({ kind: 'request', detail: `${r.method()} ${this.rel(r.url())} failed: ${err}`, url: page.url() });
    });
    page.on('response', (r) => void this.onResponse(r, page));
  }

  private async onResponse(r: Response, page: Page) {
    const url = r.url();
    if (url.includes('/api/')) this.responses.push({ method: r.request().method(), path: this.rel(url), status: r.status() });
    if (r.status() < 400) return;
    if (IGNORE_REQUEST.some((x) => x.test(url))) return;
    let msg = '';
    try {
      const body = await r.text();
      try {
        const j = JSON.parse(body) as { message?: string; errors?: unknown };
        msg = (j.message ?? body.slice(0, 160)) + (j.errors ? ` ${JSON.stringify(j.errors).slice(0, 200)}` : '');
      } catch {
        msg = body.slice(0, 160);
      }
    } catch {
      /* body gone */
    }
    const expected = this.expect4xx.some((x) => x.test(url));
    this.rec.add({
      kind: expected ? 'note' : 'request',
      detail: `${r.request().method()} ${this.rel(url)} -> ${r.status()} ${msg}${expected ? ' (expected by the step)' : ''}`,
      url: page.url(),
    });
  }

  rel(url: string): string {
    return url.startsWith(this.base) ? url.slice(this.base.length) : url;
  }

  /** Navigate to a hash route and wait for data to settle. */
  async go(hash: string) {
    await this.page.goto(`${this.base}/#${hash.startsWith('/') ? hash : `/${hash}`}`, { waitUntil: 'domcontentloaded' });
    // A hash change does not reload: after a crash (empty #root) reload so the next page renders.
    if (await this.crashed()) await this.page.reload({ waitUntil: 'domcontentloaded' });
    await this.settle();
  }

  /** True when React unmounted the app (uncaught render error: white page). */
  async crashed(): Promise<boolean> {
    return this.page.evaluate(() => (document.getElementById('root')?.childElementCount ?? 0) === 0).catch(() => false);
  }

  async settle(extra = 300) {
    await this.page.waitForLoadState('networkidle', { timeout: 8000 }).catch(() => {});
    await this.page.waitForFunction(() => !document.querySelector('[aria-busy="true"]'), null, { timeout: 5000 }).catch(() => {});
    await this.page.waitForTimeout(extra);
  }

  async signIn(token: string) {
    await this.page.goto(`${this.base}/#/signin`, { waitUntil: 'domcontentloaded' });
    await this.page.getByLabel('Personal access token').fill(token);
    await this.page.getByRole('button', { name: 'Sign in' }).click();
    await this.settle();
  }

  /** Report broken images, "not available yet" panels and red error boxes on the current page. */
  async scan(label: string) {
    const broken = await this.page.evaluate(() =>
      Array.from(document.images)
        .filter((i) => i.complete && i.naturalWidth === 0 && i.getAttribute('src'))
        .map((i) => i.currentSrc || i.src),
    );
    for (const src of new Set(broken)) this.rec.add({ kind: 'image', detail: `broken image on ${label}: ${this.rel(src)}`, url: this.page.url() });
    const found = await this.page.evaluate(() => {
      const na: string[] = [];
      const errs: string[] = [];
      for (const el of Array.from(document.querySelectorAll('h1,h2,h3,h4,p,[role=alert]'))) {
        const t = (el.textContent ?? '').trim().replace(/\s+/g, ' ');
        if (/not available yet/i.test(t) && t.length < 200) na.push(t);
      }
      for (const el of Array.from(document.querySelectorAll('.flash-error, .Flash--danger, div[data-variant="danger"][class*="Flash"]'))) {
        const t = (el.textContent ?? '').trim().replace(/\s+/g, ' ');
        if (t && t.length < 300) errs.push(t);
      }
      return { na, errs };
    });
    for (const t of new Set(found.na)) this.rec.add({ kind: 'unavailable', detail: `${label}: "${t}"`, url: this.page.url() });
    for (const t of new Set(found.errs)) this.rec.add({ kind: 'note', detail: `${label}: error box "${t}"`, url: this.page.url() });
  }

  /** The current main region's text, whitespace collapsed (for quick content checks). */
  async mainText(): Promise<string> {
    return ((await this.page.locator('main').first().textContent().catch(() => null)) ?? (await this.page.locator('body').textContent()) ?? '').replace(/\s+/g, ' ');
  }

  async close() {
    await this.browser?.close();
  }
}

/** Run one step: a failure is recorded with a screenshot and the flow goes on. */
export async function step(s: Session, name: string, fn: () => Promise<void>): Promise<boolean> {
  const rec = s.rec;
  rec.step = name;
  s.expect4xx = [];
  const t0 = Date.now();
  try {
    await fn();
    await s.scan(name).catch(() => {});
    rec.steps.push({ flow: rec.flow, step: name, ok: true, ms: Date.now() - t0 });
    process.stdout.write(`  ok   ${rec.flow} / ${name}\n`);
    return true;
  } catch (e) {
    const shot = await rec.screenshot(s.page, `FAIL-${name}`);
    let msg = rec.clean(e instanceof Error ? e.message.split('\n').slice(0, 4).join(' ') : String(e));
    msg = msg.replace(/\u001b\[\d+m/g, '').replace(/Call log:\s*/, '');
    if (await s.crashed()) {
      msg = `APP CRASHED (white page) - ${msg}`;
      await s.page.reload({ waitUntil: 'domcontentloaded' }).catch(() => {});
    }
    rec.steps.push({ flow: rec.flow, step: name, ok: false, ms: Date.now() - t0, error: msg, screenshot: shot });
    rec.add({ kind: 'fail', detail: msg, screenshot: shot, url: s.page.url() });
    process.stdout.write(`  FAIL ${rec.flow} / ${name}: ${msg}\n`);
    return false;
  }
}

export function check(cond: unknown, message: string): asserts cond {
  if (!cond) throw new Error(message);
}

/**
 * Click like a user; when another element covers the target (Playwright "intercepts pointer
 * events"), record which one and activate the target with the keyboard so the flow can go on.
 */
export async function clickOrReport(s: Session, target: Locator, what: string): Promise<boolean> {
  try {
    await target.click({ timeout: 3000 });
    return true;
  } catch {
    const bb = await target.boundingBox();
    const hit = bb
      ? await s.page.evaluate(
          ([x, y]) => {
            const e = document.elementFromPoint(x!, y!);
            return e ? `<${e.tagName.toLowerCase()} class="${String((e as HTMLElement).className)}"> "${(e.textContent ?? '').trim().slice(0, 60)}"` : 'nothing';
          },
          [bb.x + bb.width / 2, bb.y + bb.height / 2],
        )
      : 'no box';
    const shot = await s.rec.screenshot(s.page, `covered-${what}`);
    s.rec.add({ kind: 'fail', detail: `${what} cannot be clicked: covered by ${hit} (used the keyboard instead)`, screenshot: shot, url: s.page.url() });
    await target.focus();
    await s.page.keyboard.press('Enter');
    return false;
  }
}

/** Wait until some element with matching text is visible, or throw. */
export async function seeText(page: Page, re: RegExp | string, message?: string, timeout = 8000) {
  await page
    .getByText(re)
    .first()
    .waitFor({ state: 'visible', timeout })
    .catch(() => {
      throw new Error(message ?? `text ${String(re)} not visible`);
    });
}

/** Direct API call with the token (setup/verification only, never as a substitute for the UI). */
export async function api<T = unknown>(token: string, method: string, p: string, body?: unknown, base = BASE): Promise<{ status: number; data: T }> {
  const res = await fetch(`${base}/api${p}`, {
    method,
    headers: { Authorization: `token ${token}`, Accept: 'application/json', ...(body ? { 'Content-Type': 'application/json' } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await res.text();
  let data: unknown = text;
  try {
    data = text ? JSON.parse(text) : undefined;
  } catch {
    /* not JSON */
  }
  return { status: res.status, data: data as T };
}
