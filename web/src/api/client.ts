/**
 * Typed client for the GitVault REST API (crates/api/gitvault-api).
 * No DOM or React dependency; behaviour matches the former src/api.js.
 */
import type {
  Blob,
  Branch,
  Comparison,
  LegacyErrorBody,
  RateLimit,
  Ref,
  Release,
  Repo,
  ShortBranch,
  Tree,
} from './types';

/** Error carrying the HTTP status and the legacy `{message, documentation_url, status}` body. */
export class ApiError extends Error {
  /** 0 for network failures. */
  readonly status: number;
  readonly documentationUrl: string | undefined;

  constructor(status: number, message: string, documentationUrl: string | undefined) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.documentationUrl = documentationUrl;
  }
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
    if (b && typeof b.message === 'string') return new ApiError(status, b.message, b.documentation_url);
  } catch {
    /* not JSON */
  }
  return new ApiError(status, text.trim() || `HTTP ${status}`, undefined);
}

/** Percent-encode each path segment but keep the slashes (ref names, paths). */
export const encPath = (p: string): string => p.split('/').map(encodeURIComponent).join('/');

/** Decode a base64 blob to text. Returns null for binary content (contains NUL). */
export function decodeBlob(b64: string): string | null {
  const bin = atob(b64.replace(/\s/g, ''));
  const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
  if (bytes.includes(0)) return null;
  return new TextDecoder('utf-8').decode(bytes);
}

export type FetchLike = (input: string, init: { headers: Record<string, string> }) => Promise<Response>;

export interface ClientOptions {
  /** URL prefix, default `/api` (the dev proxy). */
  base?: string;
  getToken?: () => string | null;
  fetch?: FetchLike;
  onRateLimit?: (r: RateLimit) => void;
  onUnauthorized?: (e: ApiError) => void;
}

export type Id = number | string;

export class Client {
  base: string;
  getToken: () => string | null;
  fetchImpl: FetchLike;
  onRateLimit: (r: RateLimit) => void;
  onUnauthorized: (e: ApiError) => void;

  constructor(opts: ClientOptions = {}) {
    this.base = opts.base ?? '/api';
    this.getToken = opts.getToken ?? (() => null);
    this.fetchImpl = opts.fetch ?? ((input, init) => fetch(input, init));
    this.onRateLimit = opts.onRateLimit ?? (() => {});
    this.onUnauthorized = opts.onUnauthorized ?? (() => {});
  }

  /** GET a JSON resource. Throws ApiError on network, HTTP or parse failure. */
  async get<T>(path: string): Promise<T> {
    const headers: Record<string, string> = { Accept: 'application/json' };
    const t = this.getToken();
    if (t) headers.Authorization = `token ${t}`;
    let res: Response;
    try {
      res = await this.fetchImpl(this.base + path, { headers });
    } catch (e) {
      throw new ApiError(0, `Network error: ${e instanceof Error ? e.message : String(e)}`, undefined);
    }
    const rl = parseRateLimit(res.headers);
    if (rl.limit !== null || rl.remaining !== null) this.onRateLimit(rl);
    const text = await res.text();
    if (!res.ok) {
      const err = errorFromBody(res.status, text);
      if (res.status === 401) this.onUnauthorized(err);
      throw err;
    }
    try {
      return JSON.parse(text) as T;
    } catch {
      throw new ApiError(res.status, 'Invalid JSON in response', undefined);
    }
  }

  repo(id: Id): Promise<Repo> {
    return this.get(`/repositories/${id}`);
  }
  branches(id: Id, page = 1): Promise<ShortBranch[]> {
    return this.get(`/repositories/${id}/branches?per_page=100&page=${page}`);
  }
  branch(id: Id, name: string): Promise<Branch> {
    return this.get(`/repositories/${id}/branches/${encPath(name)}`);
  }
  /** @param prefix e.g. `tags` or `heads` */
  refs(id: Id, prefix = ''): Promise<Ref[]> {
    return this.get(`/repositories/${id}/git/matching-refs/${encPath(prefix)}`);
  }
  tree(id: Id, sha: string): Promise<Tree> {
    return this.get(`/repositories/${id}/git/trees/${encodeURIComponent(sha)}`);
  }
  blob(id: Id, sha: string): Promise<Blob> {
    return this.get(`/repositories/${id}/git/blobs/${encodeURIComponent(sha)}`);
  }
  compare(id: Id, base: string, head: string): Promise<Comparison> {
    return this.get(`/repositories/${id}/compare/${encPath(base)}...${encPath(head)}`);
  }
  releases(id: Id, page = 1): Promise<Release[]> {
    return this.get(`/repositories/${id}/releases?per_page=30&page=${page}`);
  }
}
