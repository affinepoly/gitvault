/**
 * Action generators for the four modes. A generator is called before each step with the live
 * session (it may look at the page) and returns the next action; the action list it produces is
 * what a repro file replays.
 */
import { ISSUE, ORG, OWNER, PR, REPO } from './config.ts';
import { DANGER, KEYS, clickables, fields, type Action, type Target } from './actions.ts';
import { MUTATIONS, STATUSES, type ApiRule } from './apimut.ts';
import { PAYLOADS, payloadsFor } from './payloads.ts';
import type { Rng } from './rng.ts';
import type { Session } from './session.ts';

export type Mode = 'monkey' | 'input' | 'url' | 'api' | 'danger';
export const MODES: Mode[] = ['monkey', 'input', 'url', 'api'];
export type Gen = (s: Session, i: number) => Promise<Action>;

const R = `/${OWNER}/${REPO}`;
export const START_PAGES: string[] = [
  '/',
  `/${OWNER}`,
  `/${OWNER}?tab=repositories`,
  `/orgs/${ORG}`,
  `/orgs/${ORG}/people`,
  `/orgs/${ORG}/repositories`,
  R,
  `${R}/tree/main`,
  `${R}/blob/main/README.md`,
  `${R}/branches`,
  `${R}/refs`,
  `${R}/compare`,
  `${R}/compare/main...feature`,
  `${R}/releases`,
  `${R}/issues`,
  `${R}/issues/${ISSUE}`,
  `${R}/issues/new`,
  `${R}/pulls`,
  `${R}/pull/${PR}`,
  `${R}/pull/${PR}/files`,
  `${R}/pull/${PR}/commits`,
  `${R}/pull/new`,
  `${R}/settings`,
  `${R}/settings/access`,
  `${R}/settings/rules`,
  `${R}/settings/branches`,
  `${R}/settings/branch_protection_rules/new`,
  `${R}/settings/hooks`,
  `${R}/settings/hooks/new`,
  `${R}/settings/keys`,
  `${R}/settings/keys/new`,
  `${R}/settings/key_links`,
  `${R}/settings/key_links/new`,
  `${R}/settings/secrets/actions`,
  `${R}/settings/variables/actions/new`,
  `${R}/settings/environments`,
  `${R}/settings/notifications`,
  '/search?q=hello',
  '/search?q=is%3Aissue+guide&type=issues',
  '/notifications',
];

/** Pages with forms (input fuzzing). */
export const FORM_PAGES: string[] = [
  `${R}/issues/new`,
  `${R}/issues/${ISSUE}`,
  `${R}/issues`,
  `${R}/pulls`,
  `${R}/pull/${PR}`,
  `${R}/pull/${PR}/files`,
  `${R}/pull/new`,
  `${R}/compare/main...feature`,
  `${R}/settings`,
  `${R}/settings/branch_protection_rules/new`,
  `${R}/settings/rules`,
  `${R}/settings/hooks/new`,
  `${R}/settings/keys/new`,
  `${R}/settings/key_links/new`,
  `${R}/settings/secrets/actions/new`,
  `${R}/settings/variables/actions/new`,
  `${R}/settings/environments/new`,
  `${R}/settings/access`,
  `${R}/branches`,
  `${R}/tree/main`,
  '/search?q=hello',
  '/',
];

/** Pages where stored user content shows up (after input fuzzing). */
const RENDER_PAGES: string[] = [`${R}/issues`, `${R}/issues?q=is%3Aissue`, `${R}/pulls`, `${R}/pull/${PR}`, `${R}/issues/${ISSUE}`, '/', `${R}/settings/hooks`, `${R}/settings/keys`, `${R}/settings/key_links`, `${R}/settings/rules`, `${R}/settings/secrets/actions`, `${R}/branches`, '/notifications', '/search?q=fuzz'];

const OPENER = /^(new|edit|add|create|comment|reply|label|milestone|assign|review|quote|new issue|new pull request|new label|new milestone|add file|new branch|add rule|add key|add webhook|add autolink|new secret|new variable|new environment|start review|submit review|add a comment)\b/i;
const SUBMIT = /^(submit|create|save|comment|add|update|confirm|apply|close with comment|new|open|merge|post|start|finish|request|set)\b/i;

function safe(t: Target): boolean {
  if (DANGER.test(t.name)) return false;
  if (/^mailto:/i.test(t.href)) return false;
  return true;
}

function pickTarget(rng: Rng, ts: Target[]): Target | null {
  const ok = ts.filter(safe);
  if (!ok.length) return null;
  // Prefer elements in an open overlay (menus, pickers) so they get exercised.
  const ov = ok.filter((t) => t.inOverlay);
  return rng.pick(ov.length && rng.chance(0.6) ? ov : ok);
}

function payloadFor(rng: Rng, t: Target, xssBias = 0.3): string {
  const field = { tag: t.tag, type: t.type, name: t.name };
  const pool = payloadsFor(field);
  // Half the time a value the form accepts (so the submit reaches the API), often with a payload in it.
  const valid = validFor(t.name, t.type);
  if (valid.length && rng.chance(0.5)) return rng.pick(valid);
  if (rng.chance(xssBias)) {
    const x = pool.filter((p) => p.kind === 'xss');
    if (x.length) return rng.pick(x).id;
  }
  return rng.pick(pool.length ? pool : PAYLOADS).id;
}

function validFor(name: string, type: string): string[] {
  const n = name.toLowerCase();
  if (/target url|url template/.test(n)) return ['plain:autolink-url', 'hybrid:autolink-url-xss', 'hybrid:autolink-url-js'];
  if (/payload url|url|homepage|website/.test(n) || type === 'url') return ['plain:url', 'hybrid:url-js', 'hybrid:url-xss'];
  if (/prefix/.test(n)) return ['plain:autolink-prefix', 'hybrid:prefix-xss'];
  if (/^key|ssh|public key/.test(n)) return ['plain:ssh-key', 'hybrid:ssh-key-xss'];
  if (/branch|pattern|ref/.test(n)) return ['plain:pattern', 'plain:branch', 'hybrid:branch-xss', 'path:dotdot', 'path:git-bad'];
  if (/email/.test(n) || type === 'email') return ['plain:email', 'hybrid:email-xss'];
  if (/^name|secret|variable/.test(n)) return ['plain:word', 'hybrid:name-xss', 'number:zero'];
  if (/title|subject|summary/.test(n)) return ['plain:sentence', 'xss:script', 'xss:img-onerror', 'unicode:rtl-override', 'long:long-1k'];
  return [];
}

/** One monkey action (shared by every mode). */
async function monkeyAction(s: Session, rng: Rng): Promise<Action> {
  const kind = rng.weighted<string>([
    [44, 'click'],
    [12, 'type'],
    [10, 'press'],
    [6, 'escape'],
    [4, 'back'],
    [2, 'forward'],
    [2, 'reload'],
    [4, 'resize'],
    [3, 'theme'],
    [4, 'scroll'],
    [4, 'goto'],
  ]);
  if (kind === 'click') {
    const t = pickTarget(rng, await clickables(s.page));
    if (t) {
      if (t.tag === 'select') return { a: 'select', t, index: rng.int(20) };
      return { a: 'click', t };
    }
  }
  if (kind === 'type') {
    const f = (await fields(s.page)).filter(safe);
    if (f.length) {
      const t = rng.pick(f);
      return { a: 'type', t, p: payloadFor(rng, t), enter: rng.chance(0.3), append: rng.chance(0.15) };
    }
  }
  switch (kind) {
    case 'press':
      return { a: 'press', keys: rng.pick(KEYS) };
    case 'escape':
      return { a: 'escape' };
    case 'back':
      return { a: 'back' };
    case 'forward':
      return { a: 'forward' };
    case 'reload':
      return { a: 'reload' };
    case 'resize':
      return { a: 'resize', width: s.width <= 400 ? 1280 : 390 };
    case 'theme':
      return { a: 'theme', mode: rng.pick(['light', 'dark', 'auto'] as const) };
    case 'scroll':
      return { a: 'scroll', y: rng.pick([400, 1200, -600, 5000]) };
    default:
      return { a: 'goto', route: rng.pick(START_PAGES) };
  }
}

export function monkeyGen(rng: Rng): Gen {
  return async (s, i) => {
    if (i === 0) return rng.chance(0.3) ? { a: 'resize', width: 390 } : { a: 'goto', route: rng.pick(START_PAGES) };
    if (s.page.url() === 'about:blank') return { a: 'goto', route: rng.pick(START_PAGES) };
    return monkeyAction(s, rng);
  };
}

export function inputGen(rng: Rng): Gen {
  const queue: Action[] = [];
  let submits = 0;
  return async (s, i) => {
    if (i === 0) return { a: 'goto', route: rng.pick(FORM_PAGES) };
    const q = queue.shift();
    if (q) return q;
    const roll = rng.next();
    if (roll < 0.3) {
      // Open a form: "New label", "Edit", "Comment", pickers…
      const opener = (await clickables(s.page)).filter(safe).filter((t) => OPENER.test(t.name) || t.inOverlay);
      if (opener.length) return { a: 'click', t: rng.pick(opener) };
    }
    if (roll < 0.85) {
      const every = (await fields(s.page)).filter(safe);
      // The top bar's search box is on every page: only now and then.
      const page = every.filter((t) => !t.header);
      const fs = page.length && !rng.chance(0.1) ? page : every;
      if (fs.length) {
        // Fill one form (or dialog) at a time and submit that form.
        const scope = rng.pick(fs).scope ?? '';
        const inScope = fs.filter((t) => (t.scope ?? '') === scope);
        const chosen = inScope.length <= 6 ? inScope : Array.from({ length: 6 }, () => rng.pick(inScope));
        for (const t of chosen.slice(1)) queue.push({ a: 'type', t, p: payloadFor(rng, t, 0.5) });
        const all = (await clickables(s.page)).filter(safe);
        const buttons = all.filter((t) => t.tag === 'button' && (t.type === 'submit' || SUBMIT.test(t.name)) && !t.header);
        const submit = scope ? buttons.filter((t) => t.scope === scope) : buttons;
        if (submit.length) queue.push({ a: 'click', t: rng.pick(submit) });
        else queue.push({ a: 'press', keys: [rng.pick(['Enter', 'Control+Enter'])] });
        submits++;
        if (submits % 2 === 0 || rng.chance(0.4)) queue.push({ a: 'goto', route: rng.pick(RENDER_PAGES) });
        const first = chosen[0] as Target;
        return { a: 'type', t: first, p: payloadFor(rng, first, 0.5) };
      }
    }
    if (rng.chance(0.25)) return { a: 'goto', route: rng.pick(rng.chance(0.5) ? FORM_PAGES : RENDER_PAGES) };
    return monkeyAction(s, rng);
  };
}

// ---- URL fuzzing ----

const ODD_SEGMENTS = ['%2e%2e', '..', '%00', '%ZZ', '%', 'a%2Fb', '%F0%9F%98%80', 'CON', 'null', 'undefined', '__proto__', 'constructor', '.git', '~', "'\"<>", '%3Cscript%3E', 'x'.repeat(600), ' ', '%20', '-', '_'];
const ODD_NUMBERS = ['0', '-1', '999999999', '99999999999999999999999', '1.5', '1e3', 'abc', '0x10', '%31', '', '3abc', ' 3'];
const QUERIES = ['?ref=', '?ref=does-not-exist', '?ref=../main', '?q=', '?q=%22', '?q=is%3Aopen%20label%3A%22', '?page=-1', '?page=0', '?page=999999', '?page=abc', '?per_page=0', '?per_page=10000', '?tab=', '?tab=%3Cb%3E', '?tab=repositories&tab=stars', '?type=x', '?state=all', '?state=%00', '?sort=nope&direction=sideways', '?diff=split', '?w=1', '?path=../../etc', '?base=x&head=y', '?expand=1', '?__proto__[x]=1', `?q=${encodeURIComponent('<img src=x onerror="window.__fuzz_xss=1">')}`];
const ANCHORS = ['#L1', '#L1-L99999', '#L-5', '#Labc', '#issuecomment-1', '#issuecomment-99999999', '#diff-abc', '#discussion_r1', '#readme', `#${encodeURIComponent('<img src=x onerror="window.__fuzz_xss=1">')}`, '#', '#%', '#top'];

function mutateRoute(rng: Rng, base: string): string {
  const [pathPart] = base.split('?');
  const segs = (pathPart ?? '/').split('/');
  const ops = rng.range(1, 3);
  let query = base.includes('?') ? base.slice(base.indexOf('?')) : '';
  let anchor = '';
  for (let k = 0; k < ops; k++) {
    const op = rng.weighted<string>([
      [3, 'owner'],
      [3, 'repo'],
      [4, 'number'],
      [4, 'segment'],
      [4, 'query'],
      [2, 'anchor'],
      [1, 'slashes'],
      [1, 'append'],
    ]);
    const nonEmpty = segs.map((x, j) => (x ? j : -1)).filter((j) => j >= 0);
    switch (op) {
      case 'owner':
        if (segs.length > 1) segs[1] = rng.pick(['nobody-xyz', 'DEV', 'dev%20', '%2e%2e', ...ODD_SEGMENTS]);
        break;
      case 'repo':
        if (segs.length > 2) segs[2] = rng.pick(['missing', 'HELLO', 'hello.git', 'hello%2F..', ...ODD_SEGMENTS]);
        break;
      case 'number': {
        const nums = segs.map((x, j) => (/^\d+$/.test(x) ? j : -1)).filter((j) => j >= 0);
        if (nums.length) segs[rng.pick(nums)] = rng.pick(ODD_NUMBERS);
        else segs.push(rng.pick(['issues', 'pull', 'releases', 'hooks']), rng.pick(ODD_NUMBERS));
        break;
      }
      case 'segment':
        if (nonEmpty.length) segs[rng.pick(nonEmpty)] = rng.pick(ODD_SEGMENTS);
        break;
      case 'query':
        query = rng.pick(QUERIES);
        break;
      case 'anchor':
        anchor = rng.pick(ANCHORS);
        break;
      case 'slashes':
        segs.splice(rng.int(segs.length) + 1, 0, '');
        break;
      case 'append':
        segs.push(rng.pick(['tree', 'blob', 'pull', 'issues', 'settings', 'compare', 'x']), rng.pick(ODD_SEGMENTS));
        break;
    }
  }
  return `${segs.join('/') || '/'}${query}${anchor}`;
}

export function urlGen(rng: Rng): Gen {
  return async (s, i) => {
    if (i === 0 && rng.chance(0.25)) return { a: 'resize', width: 390 };
    if (s.page.url() === 'about:blank' || rng.chance(0.7)) {
      const extra = [
        `${R}/blob/main/README.md`,
        `${R}/tree/feature`,
        `${R}/blob/feature/README.md`,
        `${R}/commit/main`,
        `${R}/releases/tag/v0.1.0`,
        `${R}/settings/hooks/1`,
        `${R}/settings/rules/1`,
        `${R}/settings/branch_protection_rules/main`,
        `${R}/settings/environments/x/edit`,
        `${R}/settings/secrets/actions/X`,
        `${R}/actions/runs/1`,
        `${R}/security/advisories/GHSA-x`,
        `${R}/wiki/Home`,
        `${R}/projects/1`,
        `/repo/1/issues?ref=main`,
        `/repo/abc`,
      ];
      return { a: 'goto', route: mutateRoute(rng, rng.pick([...START_PAGES, ...extra])) };
    }
    return monkeyAction(s, rng);
  };
}

// ---- API-response fuzzing ----

function escapeRe(t: string): string {
  return t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

export function apiGen(rng: Rng): Gen {
  let start = rng.pick(START_PAGES);
  let phase = 0;
  return async (s, i) => {
    if (i === 0) {
      s.apiSeen = [];
      return { a: 'goto', route: start };
    }
    // Every few steps: a new rule on an /api path the current page used, then reload.
    if (phase === 0) {
      phase = 1;
      const seen = [...new Set(s.apiSeen.map((p) => p.split('?')[0] as string))];
      const kind = rng.pick(MUTATIONS);
      const p = seen.length ? rng.pick(seen) : '/repos/';
      const scope = rng.weighted<string>([
        [6, 'exact'],
        [2, 'prefix'],
        [1, 'all'],
      ]);
      const match = scope === 'all' ? '.' : scope === 'prefix' ? `^${escapeRe(p.split('/').slice(0, 4).join('/'))}` : `^${escapeRe(p)}(\\?|$)`;
      const rule: ApiRule = { match, kind, seed: rng.int(1e9) };
      if (kind === 'status') rule.status = rng.pick(STATUSES);
      if (kind === 'slow') rule.delayMs = rng.pick([1500, 4000, 7000]);
      return { a: 'api', rule };
    }
    if (phase === 1) {
      phase = 2;
      return rng.chance(0.6) ? { a: 'reload' } : { a: 'goto', route: start };
    }
    phase++;
    if (phase > rng.range(5, 9)) {
      phase = 0;
      start = rng.pick(START_PAGES);
      s.apiSeen = [];
      return { a: 'goto', route: start };
    }
    return monkeyAction(s, rng);
  };
}

/** Dedicated phase: the run-ending actions (rename, delete, sign out…), at the end on a fresh instance. */
export function dangerGen(rng: Rng): Gen {
  return async (s, i) => {
    if (i === 0) return { a: 'goto', route: rng.pick([`${R}/settings`, `${R}/settings`, '/']) };
    const all = await clickables(s.page);
    const danger = all.filter((t) => DANGER.test(t.name));
    if (danger.length && rng.chance(0.5)) return { a: 'click', t: rng.pick(danger) };
    const fs = await fields(s.page);
    if (fs.length && rng.chance(0.5)) {
      const t = rng.pick(fs);
      return { a: 'type', t, p: rng.chance(0.5) ? rng.pick(['path:dotdot', 'path:git-bad', 'xss:attr-break', 'unicode:rtl-override', 'plain:word', 'path:empty']) : 'plain:word', enter: rng.chance(0.3) };
    }
    return monkeyAction(s, rng);
  };
}

export function generator(mode: Mode, rng: Rng): Gen {
  switch (mode) {
    case 'monkey':
      return monkeyGen(rng);
    case 'input':
      return inputGen(rng);
    case 'url':
      return urlGen(rng);
    case 'api':
      return apiGen(rng);
    case 'danger':
      return dangerGen(rng);
  }
}
