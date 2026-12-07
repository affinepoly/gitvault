/**
 * Helpers shared by the account, activity, notification and search clients:
 * query strings, and non-GET requests (the base `Client` only does GET).
 *
 * `request` (issue and pull request clients) supports any method, a JSON body,
 * and returns the response headers (for `Link` pagination) with the body.
 */
import { ApiError, apiUrl, errorFromBody, parseResource, parseRateLimit, pathSeg, type Client } from './client';

export type Query = Record<string, string | number | boolean | undefined | null>;

/** `?a=1&b=2`, skipping empty values; '' when nothing is set. */
export function qs(params: Query): string {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== '') q.set(k, String(v));
  const s = q.toString();
  return s ? `?${s}` : '';
}

/** Path segment encoding for logins, repository names and similar. */
export const seg = (s: string | number): string => pathSeg(s);

/**
 * Send a write request with the client's base URL and token. JSON bodies are
 * serialised; 204/205 and empty bodies resolve to `undefined`. A successful
 * write drops the client's GET cache, so the next read sees the change.
 */
export async function send<T = undefined>(api: Client, method: 'POST' | 'PUT' | 'PATCH' | 'DELETE', path: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json', ...api.authHeaders(true) };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  let res: Response;
  try {
    res = await fetch(apiUrl(api.base, path), { method, headers, credentials: 'same-origin', body: body === undefined ? undefined : JSON.stringify(body) });
  } catch (e) {
    throw new ApiError(0, `Network error: ${e instanceof Error ? e.message : String(e)}`, undefined);
  }
  const rl = parseRateLimit(res.headers);
  if (rl.limit !== null || rl.remaining !== null) api.onRateLimit(rl);
  const text = await res.text();
  if (!res.ok) {
    const err = errorFromBody(res.status, text);
    if (res.status === 401) api.onUnauthorized(err);
    api.checkSso(res);
    throw err;
  }
  api.clearCache();
  if (!text.trim()) return undefined as T;
  try {
    return JSON.parse(text) as T;
  } catch {
    throw new ApiError(res.status, 'Invalid JSON in response', undefined);
  }
}

export interface HttpResult<T> {
  data: T;
  headers: Headers;
  status: number;
}

/** `/repos/{owner}/{repo}` with both segments percent-encoded. */
export const repoBase = (owner: string, repo: string) => `/repos/${pathSeg(owner)}/${pathSeg(repo)}`;

export async function request<T>(client: Client, method: string, path: string, body?: unknown): Promise<HttpResult<T>> {
  const headers: Record<string, string> = { Accept: 'application/json', ...client.authHeaders(method !== 'GET' && method !== 'HEAD') };
  const init: { headers: Record<string, string>; method?: string; body?: string; cache?: RequestCache; credentials: RequestCredentials } = {
    headers,
    credentials: 'same-origin',
  };
  // GETs revalidate with the server (ETag) instead of trusting the browser cache's max-age.
  if (method === 'GET') init.cache = 'no-cache';
  else init.method = method;
  if (body !== undefined) {
    headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(body);
  }
  let res: Response;
  try {
    // FetchLike only declares `headers`; the default implementation passes the whole init on.
    res = await client.fetchImpl(apiUrl(client.base, path), init);
  } catch (e) {
    throw new ApiError(0, `Network error: ${e instanceof Error ? e.message : String(e)}`, undefined);
  }
  const rl = parseRateLimit(res.headers);
  if (rl.limit !== null || rl.remaining !== null) client.onRateLimit(rl);
  const text = await res.text();
  if (!res.ok) {
    const err = errorFromBody(res.status, text);
    if (res.status === 401) client.onUnauthorized(err);
    client.checkSso(res);
    throw err;
  }
  if (method !== 'GET') client.clearCache();
  // 202 Accepted (stats still computing) may come with an empty body.
  if (res.status === 204 || ((method !== 'GET' || res.status === 202) && text.trim() === '')) return { data: undefined as T, headers: res.headers, status: res.status };
  if (method === 'GET') return { data: parseResource<T>(res.status, text), headers: res.headers, status: res.status };
  try {
    return { data: JSON.parse(text) as T, headers: res.headers, status: res.status };
  } catch {
    throw new ApiError(res.status, 'Invalid JSON in response', undefined);
  }
}

export interface PageLinks {
  next?: number;
  prev?: number;
  first?: number;
  last?: number;
}

/** Page numbers from an RFC 5988 `Link` header (`<...&page=3>; rel="next"`). */
export function parseLinks(header: string | null): PageLinks {
  const out: PageLinks = {};
  if (!header) return out;
  for (const part of header.split(',')) {
    const m = /<([^>]*)>\s*;\s*rel="([^"]+)"/.exec(part);
    if (!m) continue;
    const page = /[?&]page=(\d+)/.exec(m[1] ?? '');
    if (!page) continue;
    const n = Number(page[1]);
    for (const rel of (m[2] ?? '').split(/\s+/)) {
      if (rel === 'next' || rel === 'prev' || rel === 'first' || rel === 'last') out[rel] = n;
    }
  }
  return out;
}

export interface Page<T> {
  items: T[];
  links: PageLinks;
}

export async function getPage<T>(client: Client, path: string): Promise<Page<T>> {
  const r = await request<T[]>(client, 'GET', path);
  return { items: r.data ?? [], links: parseLinks(r.headers.get('Link')) };
}

/**
 * Total number of items for a list endpoint, from `per_page=1` and the
 * `last` page link. Falls back to the length of the single page.
 */
export async function countItems(client: Client, path: string, query: Query): Promise<number> {
  const r = await request<unknown[]>(client, 'GET', path + qs({ ...query, per_page: 1, page: 1 }));
  const links = parseLinks(r.headers.get('Link'));
  if (links.last) return links.last;
  if (links.prev && !links.next) return links.prev + (r.data?.length ?? 0);
  return r.data?.length ?? 0;
}
