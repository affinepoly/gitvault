/**
 * API-response fuzzing: a rule names an /api path (regex on path+query, without the /api prefix)
 * and a mutation. Mutations are deterministic for a given rule seed and response body, so a rule
 * in a step list replays the same way.
 */
import type { Route } from 'playwright';
import { Rng } from './rng.ts';

export type MutationKind =
  | 'status'
  | 'slow'
  | 'truncate'
  | 'empty-body'
  | 'html-body'
  | 'null-body'
  | 'null-fields'
  | 'drop-fields'
  | 'wrong-types'
  | 'empty-arrays'
  | 'huge-arrays'
  | 'long-strings'
  | 'html-strings'
  | 'unicode-strings';

export const MUTATIONS: MutationKind[] = ['status', 'slow', 'truncate', 'empty-body', 'html-body', 'null-body', 'null-fields', 'drop-fields', 'wrong-types', 'empty-arrays', 'huge-arrays', 'long-strings', 'html-strings', 'unicode-strings'];
export const STATUSES = [401, 403, 404, 409, 422, 500, 502];

export interface ApiRule {
  /** Regex source tested against `/repos/dev/hello/issues?state=open` style paths. */
  match: string;
  method?: string;
  kind: MutationKind;
  status?: number;
  delayMs?: number;
  seed: number;
}

const HTML_STR = '<img src=x onerror="window.__fuzz_xss=1"><b>bold</b><script>window.__fuzz_xss=1</script>';
const WEIRD = '‮evil‬ 😀 Z̷a̴l̶g̴o̶ ​';

function legacyError(status: number): string {
  const message = { 401: 'Requires authentication', 403: 'Forbidden', 404: 'Not Found', 409: 'Conflict', 422: 'Validation Failed', 500: 'Internal Server Error', 502: 'Bad Gateway' }[status] ?? 'Error';
  return JSON.stringify({ message, documentation_url: 'https://docs.gitvault.com/rest', status: String(status), ...(status === 422 ? { errors: [{ resource: 'Issue', field: 'title', code: 'missing_field' }] } : {}) });
}

/** Deterministic walk over a JSON value. `p` is the per-node mutation probability. */
function mutate(v: unknown, kind: MutationKind, rng: Rng, depth = 0): unknown {
  if (depth > 12) return v;
  const p = 0.35;
  if (Array.isArray(v)) {
    if (kind === 'empty-arrays') return [];
    if (kind === 'huge-arrays' && v.length) return Array.from({ length: 1500 }, (_, i) => mutate(v[i % v.length], 'unicode-strings', rng, 99));
    return v.map((x) => mutate(x, kind, rng, depth + 1));
  }
  if (v && typeof v === 'object') {
    const out: Record<string, unknown> = {};
    for (const [k, x] of Object.entries(v as Record<string, unknown>)) {
      if (kind === 'drop-fields' && rng.chance(p)) continue;
      if (kind === 'null-fields' && rng.chance(p)) {
        out[k] = null;
        continue;
      }
      if (kind === 'wrong-types' && rng.chance(p)) {
        out[k] = wrongType(x, rng);
        continue;
      }
      out[k] = mutate(x, kind, rng, depth + 1);
    }
    return out;
  }
  if (typeof v === 'string') {
    if (kind === 'long-strings') return v + 'W'.repeat(20000);
    if (kind === 'html-strings' && !/^https?:/.test(v)) return `${v}${HTML_STR}`;
    if (kind === 'html-strings' && /url$|^https?:/.test(v) && rng.chance(0.3)) return 'javascript:window.__fuzz_xss=1';
    if (kind === 'unicode-strings') return `${v}${WEIRD}`;
  }
  return v;
}

function wrongType(x: unknown, rng: Rng): unknown {
  if (typeof x === 'string') return rng.pick([42, true, { s: x }, [x]]);
  if (typeof x === 'number') return rng.pick([String(x), -1, 1e21, 'NaN']);
  if (typeof x === 'boolean') return rng.pick(['true', 1, null]);
  if (Array.isArray(x)) return rng.pick([{}, 'array', 0]);
  if (x && typeof x === 'object') return rng.pick(['object', [x], 7]);
  return rng.pick(['', 0, {}]);
}

export async function applyRule(rule: ApiRule, route: Route, onReal5xx: (status: number, body: string) => void): Promise<void> {
  const rng = new Rng(rule.seed);
  if (rule.kind === 'status') {
    const status = rule.status ?? 500;
    await route.fulfill({ status, contentType: 'application/json; charset=utf-8', body: legacyError(status) });
    return;
  }
  if (rule.kind === 'slow') {
    await new Promise((r) => setTimeout(r, rule.delayMs ?? 4000));
    await route.continue().catch(() => {});
    return;
  }
  const res = await route.fetch();
  const status = res.status();
  const text = await res.text();
  if (status >= 500) onReal5xx(status, text);
  const headers = { ...res.headers() };
  delete headers['content-length'];
  delete headers['content-encoding'];
  const send = (body: string, contentType = 'application/json; charset=utf-8') => route.fulfill({ status, headers: { ...headers, 'content-type': contentType }, body });
  switch (rule.kind) {
    case 'truncate':
      return send(text.slice(0, Math.max(1, Math.floor(text.length * rng.next()))));
    case 'empty-body':
      return send('');
    case 'html-body':
      return send('<html><body><h1>502 Bad Gateway</h1></body></html>', 'text/html');
    case 'null-body':
      return send('null');
    default: {
      let json: unknown;
      try {
        json = JSON.parse(text);
      } catch {
        return send(text);
      }
      return send(JSON.stringify(mutate(json, rule.kind, rng)));
    }
  }
}
