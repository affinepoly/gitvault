/**
 * Typed client for the GitVault REST API (crates/api/gitvault-api).
 * No DOM or React dependency; behaviour matches the former src/api.js.
 */
import type {
  Blob,
  Branch,
  Commit,
  Comparison,
  LegacyErrorBody,
  RateLimit,
  Ref,
  Release,
  Repo,
  ShortBranch,
  Tree,
  User,
} from './types';

/** Error carrying the HTTP status and the legacy `{message, documentation_url, status}` body. */
export class ApiError extends Error {
  /** 0 for network failures. */
  readonly status: number;
  readonly documentationUrl: string | undefined;

  /** The server's `errors` details, as readable sentences (already part of `message`). */
  readonly details: string[];

  constructor(status: number, message: string, documentationUrl: string | undefined, details: string[] = []) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.documentationUrl = documentationUrl;
    this.details = details;
  }
}

/** A readable sentence for one `errors` entry (legacy REST validation errors). */
export function errorDetailText(d: unknown): string {
  if (typeof d === 'string') return d;
  if (!d || typeof d !== 'object') return '';
  const o = d as { message?: unknown; resource?: unknown; field?: unknown; code?: unknown };
  if (typeof o.message === 'string' && o.message) return o.message;
  const field = typeof o.field === 'string' ? o.field : '';
  const code = typeof o.code === 'string' ? o.code : '';
  if (!field && !code) return '';
  const what = field ? `${typeof o.resource === 'string' && o.resource ? `${o.resource} ` : ''}${field}` : String(o.resource ?? '');
  const codes: Record<string, string> = { missing: 'does not exist', missing_field: 'is missing', invalid: 'is invalid', already_exists: 'already exists', unprocessable: 'could not be processed' };
  return `${what} ${codes[code] ?? code}`.trim();
}

/** Read the `X-RateLimit-*` headers; missing or malformed ones are null. */
export function parseRateLimit(h: Headers): RateLimit {
  const num = (n: string): number | null => {
    const v = h.get(n);
    if (v === null || v.trim() === '') return null;
    const x = Number(v);
    return Number.isFinite(x) ? x : null;
  };
  return {
    limit: num('X-RateLimit-Limit'),
    remaining: num('X-RateLimit-Remaining'),
    used: num('X-RateLimit-Used'),
    reset: num('X-RateLimit-Reset'),
    resource: h.get('X-RateLimit-Resource'),
  };
}

/** Build an ApiError from a failed response, tolerating non-JSON bodies. */
export function errorFromBody(status: number, text: string): ApiError {
  try {
    const b = JSON.parse(text) as Partial<LegacyErrorBody> | null;
    if (b && typeof b.message === 'string') {
      // The details (`errors`) say what went wrong; the message alone is often only the status
      // phrase ("Unprocessable Entity", "Validation Failed").
      const details = (Array.isArray(b.errors) ? b.errors : []).map(errorDetailText).filter((t) => t && t !== b.message);
      const message = details.length ? `${b.message}: ${details.join('; ')}` : b.message;
      return new ApiError(status, message, b.documentation_url, details);
    }
  } catch {
    /* not JSON */
  }
  return new ApiError(status, text.trim() || `HTTP ${status}`, undefined);
}

/**
 * One API path segment, percent-encoded. `encodeURIComponent` keeps `.` and `..`, and the browser
 * resolves such segments (`/api/repos/../../x` is fetched as `/x`, with the token), and an empty
 * segment changes the resource (`/users/` is the API index). All three are refused with a 404,
 * so a route param like `%2e%2e` ends on the not-found state instead of another URL.
 */
export function pathSeg(s: string | number): string {
  const v = String(s);
  if (v === '' || v === '.' || v === '..') throw new ApiError(404, 'Not Found', undefined);
  return encodeURIComponent(v);
}

/** Percent-encode each path segment but keep the slashes (ref names, paths); `''` stays `''`. */
export const encPath = (p: string): string => (typeof p !== 'string' || p === '' ? '' : p.split('/').map(pathSeg).join('/'));

/**
 * The full URL of an API `path` below `base`, refusing (before any request, so before the token is
 * attached) every path that resolves outside the base path or origin. Every request that carries
 * the token goes through here.
 */
/**
 * The body of a successful GET: an API resource is always a JSON object or array. `null`, a bare
 * string or number, or an empty 200 body is refused as a malformed response, so views get their
 * error state instead of crashing on `null.field`.
 */
export function parseResource<T>(status: number, text: string): T {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    throw new ApiError(status, 'Invalid JSON in response', undefined);
  }
  if (data === null || typeof data !== 'object') throw new ApiError(502, 'Malformed response from the API', undefined);
  return data as T;
}

export function apiUrl(base: string, path: string): string {
  const origin = typeof location !== 'undefined' && location.origin && location.origin !== 'null' ? location.origin : 'http://localhost';
  const full = base + path;
  let root: URL;
  let target: URL;
  try {
    root = new URL(base.endsWith('/') ? base : `${base}/`, origin);
    target = new URL(full, origin);
  } catch {
    throw new ApiError(400, 'Refused a request to an invalid API URL', undefined);
  }
  if (target.origin !== root.origin || !`${target.pathname}/`.startsWith(root.pathname)) {
    throw new ApiError(400, 'Refused a request outside the API', undefined);
  }
  return full;
}

/** Decode a base64 blob to text. Returns null for binary content (contains NUL). */
export function decodeBlob(b64: string): string | null {
  const bin = atob(b64.replace(/\s/g, ''));
  const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
  if (bytes.includes(0)) return null;
  return new TextDecoder('utf-8').decode(bytes);
}

/**
 * `cache` is `'no-cache'` on every GET: the browser revalidates (conditional request with the
 * ETag, 304 when unchanged) instead of serving `Cache-Control: max-age` responses stale after a
 * reload. The client's own short in-memory cache is dropped on every write.
 */
export type FetchLike = (
  input: string,
  init: { headers: Record<string, string>; cache?: RequestCache; credentials?: RequestCredentials; method?: string; body?: string; redirect?: RequestRedirect },
) => Promise<Response>;

export interface ClientOptions {
  /** URL prefix, default `/api` (the dev proxy). */
  base?: string;
  getToken?: () => string | null;
  /**
   * The browser session's CSRF token (web sign-in). Without a token, writes carry it as
   * `Scoped-CSRF-Token`; the session cookie itself goes along as a same-origin credential.
   * Defaults to the client's `csrf` field.
   */
  getCsrf?: () => string | null;
  fetch?: FetchLike;
  onRateLimit?: (r: RateLimit) => void;
  onUnauthorized?: (e: ApiError) => void;
  /** A 403 carrying `X-GitVault-SSO: required; url=...`: the organization needs single sign-on first. */
  onSsoRequired?: (header: string) => void;
  /** Reuse successful non-immutable responses for this long (default 0). */
  cacheTtlMs?: number;
}

export class Client {
  base: string;
  getToken: () => string | null;
  getCsrf: () => string | null;
  /** The session's CSRF token, kept up to date by the sign-in calls (`api/signin.ts`). */
  csrf: string | null = null;
  fetchImpl: FetchLike;
  onRateLimit: (r: RateLimit) => void;
  onUnauthorized: (e: ApiError) => void;
  onSsoRequired: (header: string) => void;
  /** How long non-immutable responses are reused; 0 disables reuse (in-flight requests are still shared). */
  cacheTtlMs: number;
  private cache = new Map<string, { at: number; done: boolean; immutable: boolean; value: Promise<{ data: unknown; headers: Headers }> }>();

  constructor(opts: ClientOptions = {}) {
    this.base = opts.base ?? '/api';
    this.getToken = opts.getToken ?? (() => null);
    this.getCsrf = opts.getCsrf ?? (() => this.csrf);
    this.fetchImpl = opts.fetch ?? ((input, init) => fetch(input, init));
    this.onRateLimit = opts.onRateLimit ?? (() => {});
    this.onUnauthorized = opts.onUnauthorized ?? (() => {});
    this.onSsoRequired = opts.onSsoRequired ?? (() => {});
    this.cacheTtlMs = opts.cacheTtlMs ?? 0;
  }

  /** GET a JSON resource. Throws ApiError on network, HTTP or parse failure. */
  async get<T>(path: string): Promise<T> {
    return (await this.getWithHeaders<T>(path)).data;
  }

  /**
   * GET a JSON resource and keep the response headers (for `Link` pagination).
   * Identical concurrent requests share one fetch, and successful responses are cached: forever
   * for SHA-addressed git objects (immutable), `cacheTtlMs` for everything else. Errors are not cached.
   */
  getWithHeaders<T>(path: string): Promise<{ data: T; headers: Headers }> {
    const now = Date.now();
    const hit = this.cache.get(path);
    if (hit && (!hit.done || hit.immutable || now - hit.at < this.cacheTtlMs)) return hit.value as Promise<{ data: T; headers: Headers }>;
    const value = this.fetchJson<T>(path);
    const entry = { at: now, done: false, immutable: isImmutablePath(path), value };
    this.cache.set(path, entry);
    value.then(
      () => {
        entry.done = true;
        entry.at = Date.now();
      },
      () => {
        if (this.cache.get(path) === entry) this.cache.delete(path);
      },
    );
    if (this.cache.size > MAX_CACHE) {
      const oldest = this.cache.keys().next().value;
      if (oldest !== undefined) this.cache.delete(oldest);
    }
    return value;
  }

  /** Store a response under another path that is known to return the same data (e.g. a tree fetched by ref, under its SHA). */
  prime(path: string, data: unknown): void {
    this.cache.set(path, { at: Date.now(), done: true, immutable: isImmutablePath(path), value: Promise.resolve({ data, headers: new Headers() }) });
  }

  /**
   * Credentials for a request: the token when there is one; otherwise the session cookie (sent by
   * the browser) plus, on writes, the CSRF header.
   */
  authHeaders(write: boolean): Record<string, string> {
    const t = this.getToken();
    if (t) return { Authorization: `token ${t}` };
    const csrf = write ? this.getCsrf() : null;
    return csrf ? { 'Scoped-CSRF-Token': csrf } : {};
  }

  /** Report a 403 that asks for single sign-on (the `X-GitVault-SSO` header) to `onSsoRequired`. */
  checkSso(res: Response): void {
    const h = res.status === 403 ? res.headers.get('X-GitVault-SSO') : null;
    if (h && /^\s*required\b/i.test(h)) this.onSsoRequired(h);
  }

  /** Drop cached responses (call when the token changes). */
  clearCache(): void {
    this.cache.clear();
  }

  private async fetchJson<T>(path: string): Promise<{ data: T; headers: Headers }> {
    const headers: Record<string, string> = { Accept: 'application/json', ...this.authHeaders(false) };
    let res: Response;
    try {
      res = await this.fetchImpl(apiUrl(this.base, path), { headers, cache: 'no-cache', credentials: 'same-origin' });
    } catch (e) {
      throw new ApiError(0, `Network error: ${e instanceof Error ? e.message : String(e)}`, undefined);
    }
    const rl = parseRateLimit(res.headers);
    if (rl.limit !== null || rl.remaining !== null) this.onRateLimit(rl);
    const text = await res.text();
    if (!res.ok) {
      const err = errorFromBody(res.status, text);
      if (res.status === 401) this.onUnauthorized(err);
      this.checkSso(res);
      throw err;
    }
    return { data: parseResource<T>(res.status, text), headers: res.headers };
  }

  /** The signed-in user. 404 until the backend mounts `/user`. */
  async user(): Promise<User> {
    return this.get('/user');
  }
  /** Look a repository up by numeric id (used to redirect old `/repo/{id}` links). */
  async repoById(id: number | string): Promise<Repo> {
    return this.get(`/repositories/${pathSeg(id)}`);
  }
  async repo(r: RepoRef): Promise<Repo> {
    return this.get(repoBase(r));
  }
  async branches(r: RepoRef, page = 1): Promise<ShortBranch[]> {
    return this.get(`${repoBase(r)}/branches?per_page=100&page=${page}`);
  }
  async branch(r: RepoRef, name: string): Promise<Branch> {
    return this.get(`${repoBase(r)}/branches/${encPath(name)}`);
  }
  /** @param prefix e.g. `tags` or `heads` */
  async refs(r: RepoRef, prefix = ''): Promise<Ref[]> {
    return this.get(`${repoBase(r)}/git/matching-refs/${encPath(prefix)}`);
  }
  async tree(r: RepoRef, sha: string, recursive = false): Promise<Tree> {
    return this.get(`${repoBase(r)}/git/trees/${pathSeg(sha)}${recursive ? '?recursive=1' : ''}`);
  }
  async blob(r: RepoRef, sha: string): Promise<Blob> {
    return this.get(`${repoBase(r)}/git/blobs/${pathSeg(sha)}`);
  }
  /** Commits on `sha` (a ref or commit), optionally touching `path`. `total` comes from the `Link` header. */
  async commits(r: RepoRef, opts: { sha?: string; path?: string; perPage?: number } = {}): Promise<{ commits: Commit[]; total: number | null }> {
    const q = new URLSearchParams();
    if (opts.sha) q.set('sha', opts.sha);
    if (opts.path) q.set('path', opts.path);
    q.set('per_page', String(opts.perPage ?? 1));
    const { data, headers } = await this.getWithHeaders<Commit[]>(`${repoBase(r)}/commits?${q}`);
    return { commits: data, total: lastPage(headers.get('Link'), data.length, opts.perPage ?? 1) };
  }
  /** One commit by ref name or SHA. */
  async commit(r: RepoRef, ref: string): Promise<Commit> {
    return this.get(`${repoBase(r)}/commits/${encPath(ref)}`);
  }
  async compare(r: RepoRef, base: string, head: string): Promise<Comparison> {
    return this.get(`${repoBase(r)}/compare/${encPath(base)}...${encPath(head)}`);
  }
  async releases(r: RepoRef, page = 1): Promise<Release[]> {
    return this.get(`${repoBase(r)}/releases?per_page=30&page=${page}`);
  }
  async releaseByTag(r: RepoRef, tag: string): Promise<Release> {
    return this.get(`${repoBase(r)}/releases/tags/${encPath(tag)}`);
  }
  async latestRelease(r: RepoRef): Promise<Release> {
    return this.get(`${repoBase(r)}/releases/latest`);
  }
}

const MAX_CACHE = 500;
const SHA = '[0-9a-f]{40}';
const IMMUTABLE = new RegExp(`/git/(trees|blobs|commits|tags)/${SHA}$|/commits/${SHA}$`, 'i');
/** Git objects addressed by full SHA never change. */
export const isImmutablePath = (path: string): boolean => IMMUTABLE.test(path);

/** Owner and name of a repository, as in the public `/repos/{owner}/{repo}` URLs. */
export interface RepoRef {
  owner: string;
  repo: string;
}

export const repoBase = (r: RepoRef): string => `/repos/${pathSeg(r.owner)}/${pathSeg(r.repo)}`;

/**
 * Item count from a `Link` header when one item is requested per page: the `last` page number.
 * Without a `last` link everything fit on the first page.
 */
export function lastPage(link: string | null, got: number, perPage: number): number | null {
  if (perPage !== 1) return null;
  const m = link?.match(/<([^>]*)>;\s*rel="last"/);
  if (!m?.[1]) return got;
  const page = new URL(m[1], 'http://x').searchParams.get('page');
  const n = page ? Number(page) : NaN;
  return Number.isFinite(n) ? n : null;
}
