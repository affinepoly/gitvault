/**
 * Helpers shared by the account, activity, notification and search clients:
 * query strings, and non-GET requests (the base `Client` only does GET).
 */
import { ApiError, errorFromBody, parseRateLimit, type Client } from './client';

export type Query = Record<string, string | number | boolean | undefined | null>;

/** `?a=1&b=2`, skipping empty values; '' when nothing is set. */
export function qs(params: Query): string {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== '') q.set(k, String(v));
  const s = q.toString();
  return s ? `?${s}` : '';
}

/** Path segment encoding for logins, repository names and similar. */
export const seg = (s: string): string => encodeURIComponent(s);

/**
 * Send a write request with the client's base URL and token. JSON bodies are
 * serialised; 204/205 and empty bodies resolve to `undefined`. A successful
 * write drops the client's GET cache, so the next read sees the change.
 */
export async function send<T = undefined>(api: Client, method: 'POST' | 'PUT' | 'PATCH' | 'DELETE', path: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json' };
  const t = api.getToken();
  if (t) headers.Authorization = `token ${t}`;
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  let res: Response;
  try {
    res = await fetch(api.base + path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  } catch (e) {
    throw new ApiError(0, `Network error: ${e instanceof Error ? e.message : String(e)}`, undefined);
  }
  const rl = parseRateLimit(res.headers);
  if (rl.limit !== null || rl.remaining !== null) api.onRateLimit(rl);
  const text = await res.text();
  if (!res.ok) {
    const err = errorFromBody(res.status, text);
    if (res.status === 401) api.onUnauthorized(err);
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
