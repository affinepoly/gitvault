/**
 * One browser context driving the app, with every oracle wired in: page errors, console errors,
 * dialogs and the XSS marker, unexpected origins and token leaks, backend 5xx, request loops,
 * white pages, live script / on* / javascript: in the DOM, 390px overflow and stuck spinners.
 * Findings are collected per step; `check()` runs the DOM oracles after each action.
 */
import type { Browser, BrowserContext, Page, Request, Route } from 'playwright';
import { BASE, appUrl, routeOf, routeTemplate } from './config.ts';
import { XSS_MARKER } from './payloads.ts';
import { applyRule, type ApiRule } from './apimut.ts';
import { installPageHelpers } from './pagehelpers.ts';

export type Severity = 'critical' | 'high' | 'medium' | 'low';
export type Kind =
  | 'xss-exec'
  | 'token-leak'
  | 'xss-dom'
  | 'external-request'
  | 'pageerror'
  | 'white-page'
  | 'backend-5xx'
  | 'request-loop'
  | 'stuck-spinner'
  | 'escape-overlay'
  | 'console-error'
  | 'overflow-390'
  | 'covered-click'
  | 'nav-error'
  | 'write-404'
  | 'unsafe-url';

export const SEVERITY: Record<Kind, Severity> = {
  'xss-exec': 'critical',
  'token-leak': 'critical',
  'xss-dom': 'high',
  'external-request': 'medium',
  pageerror: 'high',
  'white-page': 'high',
  'backend-5xx': 'high',
  'request-loop': 'medium',
  'stuck-spinner': 'medium',
  'escape-overlay': 'low',
  'console-error': 'medium',
  'overflow-390': 'low',
  'covered-click': 'low',
  'nav-error': 'low',
  'write-404': 'low',
  'unsafe-url': 'medium',
};

export interface Finding {
  kind: Kind;
  /** Normalised text the signature is built from (no ids, numbers or payload text). */
  key: string;
  /** Full detail for the report (token scrubbed). */
  detail: string;
  route: string;
  step: number;
  side: 'frontend' | 'backend';
  /** The API mutation rule in force when it happened (API-response mode), if any. */
  api?: string;
}

/** Kinds whose cause does not depend on the page they show up on (one signature for all routes). */
const ROUTELESS = new Set<Kind>(['pageerror', 'console-error', 'external-request', 'token-leak', 'backend-5xx', 'write-404']);
export function signature(f: Pick<Finding, 'kind' | 'key' | 'route' | 'api'>): string {
  const routeless = ROUTELESS.has(f.kind) || (f.kind === 'white-page' && f.key.startsWith('after '));
  return `${f.kind}|${routeless ? '*' : routeTemplate(f.route)}|${f.key}${f.api ? ' [api]' : ''}`;
}

/** Make a message signature-friendly: drop numbers, hashes, quoted payloads, long runs. */
export function normalise(s: string): string {
  return s
    .replace(/https?:\/\/[^\s"')]+/g, (u) => {
      try {
        const x = new URL(u);
        return x.origin === new URL(BASE).origin ? routeTemplate(x.pathname) : `${x.protocol}//${x.host}`;
      } catch {
        return '<url>';
      }
    })
    .replace(/\b[0-9a-f]{7,40}\b/g, '<h>')
    .replace(/\d+/g, '<n>')
    .replace(/(.)\1{8,}/g, '$1…')
    .replace(/\s+/g, ' ')
    .slice(0, 220);
}

/** Console noise that is not a bug. */
const CONSOLE_IGNORE = [
  /Failed to load resource/, // the response listener reports these with more detail
  /net::ERR_ABORTED/,
  /net::ERR_FAILED/, // external requests the harness aborts on purpose
  /Download the React DevTools/,
];

export interface ContextOpts {
  width?: number;
  height?: number;
  colorScheme?: 'light' | 'dark';
}

const escapeRe = (t: string) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

export class Session {
  ctx!: BrowserContext;
  page!: Page;
  readonly browser: Browser;
  readonly token: string;
  private scrubRe: RegExp;
  findings: Finding[] = [];
  stepNo = 0;
  /** API mutation rules in force (API-response mode). */
  apiRules: ApiRule[] = [];
  private injected = new WeakSet<Request>();
  private reqTimes = new Map<string, number[]>();
  private loopsSeen = new Set<string>();
  private spinner: { route: string; since: number } | null = null;
  /** Ongoing 5xx/body captures (awaited by settle). */
  private pending = new Set<Promise<unknown>>();
  width = 1280;
  private lastError: { msg: string; step: number } | null = null;
  /** /api paths (without the prefix, with query) requested since the last reset. */
  apiSeen: string[] = [];
  /** Non-GET API calls and their status (to see what the forms actually wrote). */
  writes: string[] = [];

  constructor(browser: Browser, token: string) {
    this.browser = browser;
    this.token = token;
    this.scrubRe = new RegExp(escapeRe(token), 'g');
  }

  clean(s: string): string {
    return this.token ? s.replace(this.scrubRe, '<token>') : s;
  }

  route(): string {
    return routeOf(this.page.url()) ?? this.page.url();
  }

  add(kind: Kind, key: string, detail: string, side: Finding['side'] = 'frontend') {
    const rule = this.apiRules[0];
    const f: Finding = { kind, key: normalise(this.clean(key)), detail: this.clean(detail).slice(0, 4000), route: this.route(), step: this.stepNo, side };
    // Under an API mutation, client-side findings are about robustness against that mutation.
    if (rule && side === 'frontend') f.api = `${rule.kind}${rule.status ? ` ${rule.status}` : ''}`;
    const sig = signature(f);
    if (this.findings.some((x) => signature(x) === sig)) return;
    this.findings.push(f);
  }

  async open(opts: ContextOpts = {}) {
    this.width = opts.width ?? 1280;
    this.ctx = await this.browser.newContext({
      viewport: { width: this.width, height: opts.height ?? 900 },
      colorScheme: opts.colorScheme ?? 'light',
      deviceScaleFactor: 1,
      acceptDownloads: false,
      serviceWorkers: 'block',
    });
    // Signed in from the first document: the token goes into sessionStorage like the sign-in form
    // does. Also install the marker probes (alert/confirm/prompt are caught via `dialog`).
    await this.ctx.addInitScript(
      ([t]) => {
        try {
          if (!sessionStorage.getItem('gitvault.fuzz.signedout')) sessionStorage.setItem('gitvault.token', t as string);
        } catch {
          /* storage blocked */
        }
      },
      [this.token],
    );
    await this.ctx.addInitScript(installPageHelpers);
    await this.ctx.route('**/*', (route) => this.onRoute(route));
    this.page = await this.ctx.newPage();
    this.page.setDefaultTimeout(5000);
    this.page.setDefaultNavigationTimeout(15000);
    this.attach(this.page);
    this.ctx.on('page', (p) => {
      if (p === this.page) return;
      // Popups (target=_blank): note where they go and close them.
      void p.waitForLoadState('domcontentloaded').catch(() => {}).then(async () => {
        const u = p.url();
        if (u && !u.startsWith(BASE) && u !== 'about:blank' && !u.startsWith('chrome-error:') && !/^https?:/.test(u)) this.add('external-request', `popup to ${safeOrigin(u)}`, `a link opened a window on ${u}`);
        await p.close().catch(() => {});
      });
    });
  }

  async close() {
    await this.ctx?.close().catch(() => {});
  }

  private async onRoute(route: Route) {
    const req = route.request();
    const url = req.url();
    if (!url.startsWith(BASE) && !url.startsWith('data:') && !url.startsWith('blob:')) {
      // Nothing leaves the machine: external requests are recorded (see `request`) and aborted.
      await route.abort('blockedbyclient').catch(() => {});
      return;
    }
    if (this.apiRules.length && new URL(url).pathname.startsWith('/api/')) {
      const p = new URL(url).pathname.slice(4) + new URL(url).search;
      const rule = this.apiRules.find((r) => new RegExp(r.match).test(p) && (!r.method || r.method === req.method()));
      if (rule) {
        this.injected.add(req);
        try {
          await applyRule(rule, route, (status, body) => {
            if (status >= 500) this.add('backend-5xx', `${req.method()} ${routeTemplate(p)} -> ${status}`, `${req.method()} ${url} -> ${status}\nrequest body: ${req.postData()?.slice(0, 800) ?? ''}\nresponse: ${body.slice(0, 800)}`, 'backend');
          });
        } catch {
          await route.continue().catch(() => {});
        }
        return;
      }
    }
    await route.continue().catch(() => {});
  }

  private attach(page: Page) {
    page.on('pageerror', (e) => {
      const msg = `${e.name}: ${e.message}`;
      this.lastError = { msg, step: this.stepNo };
      this.add('pageerror', msg, `${msg}\n${(e.stack ?? '').split('\n').slice(0, 16).join('\n')}`);
    });
    page.on('console', (m) => {
      if (m.type() !== 'error') return;
      const text = m.text();
      if (CONSOLE_IGNORE.some((r) => r.test(text))) return;
      this.add('console-error', classifyConsole(text), `${text.slice(0, 1500)}\nat ${m.location().url}:${m.location().lineNumber}`);
    });
    page.on('dialog', (d) => {
      // The app's own "leave with unsaved changes?" prompt (editors, ruleset form) is not script
      // execution: leave the page as a user would and record nothing.
      if (d.type() === 'beforeunload') {
        void d.accept().catch(() => {});
        return;
      }
      this.add('xss-exec', `dialog ${d.type()}`, `a ${d.type()} dialog opened with message ${JSON.stringify(d.message().slice(0, 200))}`);
      void d.dismiss().catch(() => {});
    });
    page.on('request', (r) => void this.onRequest(r));
    page.on('response', (r) => {
      const st = r.status();
      const req = r.request();
      if (req.method() !== 'GET' && r.url().startsWith(`${BASE}/api/`) && !this.injected.has(req)) {
        const p = routeTemplate(new URL(r.url()).pathname.slice(4));
        this.writes.push(`${req.method()} ${p} ${st}`);
        // A form that writes to an endpoint the server does not have.
        if (st === 404 || st === 405) this.add('write-404', `${req.method()} ${p} -> ${st}`, `${req.method()} ${r.url()} -> ${st}`, 'backend');
      }
      if (st >= 400 && req.isNavigationRequest() && req.frame() === page.mainFrame() && r.url().startsWith(BASE)) {
        // A link or route that leaves the app for a document the server does not have.
        this.add('nav-error', `document ${st} ${routeTemplate(new URL(r.url()).pathname)}`, `navigation to ${r.url()} answered ${st} (not an app page)`);
      }
      if (st < 500) return;
      if (this.injected.has(req)) return;
      const url = r.url();
      if (!url.startsWith(`${BASE}/api/`)) {
        if (url.startsWith(BASE)) this.add('backend-5xx', `${req.method()} static ${st}`, `${req.method()} ${url} -> ${st}`, 'backend');
        return;
      }
      const p = new URL(url).pathname.slice(4);
      const job = r
        .text()
        .catch(() => '')
        .then((body) => this.add('backend-5xx', `${req.method()} ${routeTemplate(p)} -> ${st}`, `${req.method()} ${url} -> ${st}\nrequest body: ${req.postData()?.slice(0, 1500) ?? ''}\nresponse: ${body.slice(0, 1500)}`, 'backend'));
      this.pending.add(job);
      void job.finally(() => this.pending.delete(job));
    });
  }

  private async onRequest(r: Request) {
    const url = r.url();
    if (url.startsWith('data:') || url.startsWith('blob:')) return;
    const onBase = url.startsWith(BASE);
    const isApi = url.startsWith(`${BASE}/api/`);
    // Token: only ever in the Authorization header of /api requests.
    if (this.token) {
      let headers: Record<string, string> = {};
      try {
        headers = await r.allHeaders();
      } catch {
        headers = r.headers();
      }
      const inUrl = url.includes(this.token) || safeDecode(url).includes(this.token);
      const inBody = (r.postData() ?? '').includes(this.token);
      const hdrs = Object.entries(headers).filter(([, v]) => v.includes(this.token)).map(([k]) => k);
      const badHeader = hdrs.some((h) => h !== 'authorization') || (hdrs.length > 0 && !isApi);
      if (inUrl || inBody || badHeader) {
        this.add('token-leak', `token in ${inUrl ? 'url' : inBody ? 'body' : `header ${hdrs.join(',')}`} to ${onBase ? routeTemplate(new URL(url).pathname) : safeOrigin(url)}`, `request ${r.method()} ${this.clean(url)} carried the token (${[inUrl && 'url', inBody && 'body', ...hdrs].filter(Boolean).join(', ')})`);
      }
    }
    if (!onBase) {
      // A user following a help link is a navigation, not the app reaching out on its own; only
      // script-driven navigations to javascript:/data: and sub-resources count.
      if (r.isNavigationRequest() && r.frame() === this.page.mainFrame() && /^https?:/.test(url)) return;
      this.add('external-request', `${r.resourceType()} to ${safeOrigin(url)}`, `${r.method()} ${url} (${r.resourceType()}) from ${this.page.url()}`);
      return;
    }
    if (isApi) this.apiSeen.push(url.slice(BASE.length + 4));
    // Request loops: the same request too often in a short window.
    const key = `${r.method()} ${url}`;
    const now = Date.now();
    const times = (this.reqTimes.get(key) ?? []).filter((t) => now - t < 4000);
    times.push(now);
    this.reqTimes.set(key, times);
    if (times.length > 12 && !this.loopsSeen.has(key)) {
      this.loopsSeen.add(key);
      const p = isApi ? new URL(url).pathname.slice(4) : new URL(url).pathname;
      this.add('request-loop', `${r.method()} ${routeTemplate(p)}`, `${times.length} identical requests in 4s: ${key}`);
    }
  }

  /** Wait for the page to calm down (short: thousands of steps). */
  async settle(ms = 120) {
    await this.page.waitForLoadState('domcontentloaded', { timeout: 5000 }).catch(() => {});
    await this.page.waitForTimeout(ms);
    await this.page
      .waitForFunction(() => !document.querySelector('[aria-busy="true"]'), null, { timeout: 2500, polling: 100 })
      .catch(() => {});
    if (this.pending.size) await Promise.race([Promise.allSettled([...this.pending]), this.page.waitForTimeout(1500)]);
  }

  async goto(route: string) {
    const target = appUrl(route);
    const before = this.page.url();
    try {
      await this.page.goto(target, { waitUntil: 'domcontentloaded' });
    } catch (e) {
      this.add('nav-error', 'goto failed', `goto ${route}: ${String(e).slice(0, 300)}`);
    }
    // In hash mode a hash-only change keeps the document; recover from a crashed app first.
    if (before.split('#')[0] === target.split('#')[0] && (await this.crashed())) await this.page.reload({ waitUntil: 'domcontentloaded' }).catch(() => {});
  }

  async crashed(): Promise<boolean> {
    return this.page.evaluate(() => (document.getElementById('root')?.childElementCount ?? 1) === 0).catch(() => false);
  }

  /** DOM oracles after a step. Returns true when the page is blank (caller may recover). */
  async check(): Promise<boolean> {
    const url = this.page.url();
    if (url === 'about:blank') return false;
    if (!url.startsWith(BASE)) {
      if (url !== 'about:blank' && !url.startsWith('chrome-error:') && !/^https?:/.test(url)) this.add('external-request', `navigated to ${safeOrigin(url)}`, `the tab navigated away to ${url}`);
      await this.page.goBack().catch(() => {});
      if (!this.page.url().startsWith(BASE)) await this.goto('/');
      return false;
    }
    const r = await this.page
      .evaluate(
        ([marker]) => {
          const w = window as unknown as Record<string, unknown>;
          const root = document.getElementById('root');
          const text = (document.body?.innerText ?? '').trim();
          const bad: string[] = [];
          const desc = (el: Element) => {
            const h = el as HTMLElement;
            const cls = typeof h.className === 'string' ? h.className.split(/\s+/).filter(Boolean).slice(0, 2).map((c) => c.replace(/^[A-Za-z0-9-]+_(?=[A-Za-z])/, '').replace(/^prc-(.*?)-[\w-]{5}$/, '$1')).join('.') : '';
            return `<${el.tagName.toLowerCase()}${h.id ? `#${h.id}` : ''}${cls ? `.${cls}` : ''}>`;
          };
          // Live script / handlers / javascript: URLs anywhere under <body>.
          for (const el of Array.from(document.body?.querySelectorAll('*') ?? [])) {
            const tag = el.tagName.toLowerCase();
            if (tag === 'script') {
              bad.push(`live <script> ${desc(el.parentElement ?? el)}: ${(el.textContent ?? '').slice(0, 80)}${(el as HTMLScriptElement).src}`);
              continue;
            }
            if (['iframe', 'object', 'embed', 'base', 'frame', 'frameset', 'applet'].includes(tag)) bad.push(`<${tag}> element in page ${desc(el.parentElement ?? el)}`);
            if (tag === 'meta' && el.getAttribute('http-equiv')) bad.push(`<meta http-equiv> in body`);
            for (const a of Array.from(el.attributes)) {
              const n = a.name.toLowerCase();
              const v = a.value.replace(/[\u0000- ]/g, '').toLowerCase();
              if (n.startsWith('on')) bad.push(`${n}= attribute on ${desc(el)}: ${a.value.slice(0, 80)}`);
              else if (['href', 'src', 'action', 'formaction', 'data', 'xlink:href', 'srcdoc', 'poster'].includes(n)) {
                // React 19 swaps javascript: URLs for a throwing stub: not executable, reported apart.
                if (v.startsWith('javascript:') && a.value.includes('React has blocked a javascript: URL')) bad.push(`blocked: ${n}=javascript: (React-blocked) on ${desc(el)}`);
                else if (v.startsWith('javascript:') || v.startsWith('vbscript:')) bad.push(`${n}=${a.value.slice(0, 60)} on ${desc(el)}`);
                else if (v.startsWith('data:text/html') || (n === 'srcdoc' && v)) bad.push(`${n}=${a.value.slice(0, 60)} on ${desc(el)}`);
              }
            }
          }
          // Spinners still on screen.
          // Primer keeps hidden spinners in inputs (visibility: hidden), so look at the painted svg.
          const spin = Array.from(document.querySelectorAll('[aria-busy="true"], [data-component="Spinner"] svg, svg[class*="SpinnerAnimation"], [role="progressbar"]')).filter((el) => {
            const b = el.getBoundingClientRect();
            const cs = getComputedStyle(el);
            return b.width > 0 && b.height > 0 && cs.visibility === 'visible' && cs.display !== 'none' && Number(cs.opacity) > 0.05;
          }).length;
          // Horizontal overflow and the element sticking out the most.
          const vw = window.innerWidth;
          const sw = document.documentElement.scrollWidth;
          let culprit = '';
          if (sw > vw + 2 && vw <= 400) {
            let best: Element | null = null;
            let bestRight = vw + 2;
            for (const el of Array.from(document.body.querySelectorAll('*'))) {
              const b = el.getBoundingClientRect();
              if (b.width === 0 || b.right <= bestRight) continue;
              // Skip children of an element that scrolls on its own.
              let p: Element | null = el.parentElement;
              let clipped = false;
              while (p && p !== document.body) {
                const ov = getComputedStyle(p).overflowX;
                if (ov === 'auto' || ov === 'scroll' || ov === 'hidden' || ov === 'clip') {
                  clipped = true;
                  break;
                }
                p = p.parentElement;
              }
              if (clipped) continue;
              best = el;
              bestRight = b.right;
            }
            culprit = best ? `${desc(best.parentElement ?? best)} > ${desc(best)} right=${Math.round(bestRight)} "${(best.textContent ?? '').trim().slice(0, 40)}"` : `scrollWidth ${sw}`;
          }
          return {
            marker: w[marker as string] !== undefined,
            blank: !text || (root ? root.childElementCount === 0 : false),
            text: text.slice(0, 200),
            bad: bad.slice(0, 10),
            spin,
            overflow: sw > vw + 2 ? { vw, sw, culprit } : null,
          };
        },
        [XSS_MARKER],
      )
      .catch(() => null);
    if (!r) return false;
    if (r.marker) this.add('xss-exec', 'marker set', `window.${XSS_MARKER} was set: an injected payload executed`);
    for (const b of r.bad) {
      if (b.startsWith('blocked: ')) this.add('unsafe-url', b.slice(9).replace(/ on .*$/, ''), `${b.slice(9)}: a javascript: URL from data reached the DOM; React 19 replaced it with a throwing stub`);
      else this.add('xss-dom', b.replace(/:.*$/, ''), b);
    }
    if (r.blank) {
      const cause = this.lastError && this.lastError.step === this.stepNo ? this.lastError.msg : '';
      this.add('white-page', cause ? `after ${cause}` : 'blank page', `no visible body text (root empty) at ${url}${cause ? ` after the uncaught ${cause}` : ''}`);
    }
    if (/Unexpected Application Error|Something went wrong/i.test(r.text)) this.add('white-page', 'error screen', r.text);
    if (r.overflow && this.width <= 400) this.add('overflow-390', r.overflow.culprit.replace(/right=\d+/, '').replace(/"[^"]*"$/, ''), `scrollWidth ${r.overflow.sw} > ${r.overflow.vw}: ${r.overflow.culprit}`);
    const route = routeTemplate(this.route());
    if (r.spin > 0) {
      if (!this.spinner || this.spinner.route !== route) this.spinner = { route, since: Date.now() };
      else if (Date.now() - this.spinner.since > 15000) this.add('stuck-spinner', 'spinner > 15s', `spinner visible for ${Math.round((Date.now() - this.spinner.since) / 1000)}s`);
    } else this.spinner = null;
    return r.blank;
  }

  /** At the end of a sequence: if a spinner is up, wait until it has been 15s and look again. */
  async finalSpinnerCheck() {
    if (!this.spinner) return;
    const wait = 15500 - (Date.now() - this.spinner.since);
    if (wait > 0) await this.page.waitForTimeout(Math.min(wait, 16000));
    await this.check();
  }

  async resize(width: number) {
    this.width = width;
    await this.page.setViewportSize({ width, height: width <= 400 ? 844 : 900 });
  }

  async theme(mode: 'light' | 'dark' | 'auto') {
    await this.page.emulateMedia({ colorScheme: mode === 'auto' ? 'light' : mode });
    await this.page
      .evaluate((m) => {
        document.documentElement.setAttribute('data-color-mode', m);
        try {
          if (m === 'auto') localStorage.removeItem('gitvault.colorMode');
          else localStorage.setItem('gitvault.colorMode', m);
        } catch {
          /* storage blocked */
        }
      }, mode)
      .catch(() => {});
  }
}

function classifyConsole(text: string): string {
  const react = /Minified React error #(\d+)/.exec(text);
  if (react) return `React error #${react[1]}`;
  if (/Maximum update depth/.test(text)) return 'React: maximum update depth';
  if (/unique "key"/.test(text)) return 'React: missing key';
  return text.split('\n')[0] ?? text;
}

function safeOrigin(u: string): string {
  try {
    const x = new URL(u);
    return `${x.protocol}//${x.host}`;
  } catch {
    return u.slice(0, 40);
  }
}
function safeDecode(u: string): string {
  try {
    return decodeURIComponent(u);
  } catch {
    return u;
  }
}
