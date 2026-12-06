// @ts-check
/**
 * Typed client for the GitVault REST API (crates/api/gitvault-api).
 * Dependency-free; types are JSDoc so `tsc --checkJs` can verify callers.
 */

/** @typedef {{ message: string, documentation_url?: string, status?: string }} LegacyErrorBody */
/** @typedef {{ limit: number|null, remaining: number|null, used: number|null, reset: number|null, resource: string|null }} RateLimit */
/** @typedef {{ sha: string, url: string }} ShaUrl */
/** @typedef {{ name: string, email: string, date: string }} Actor */
/** @typedef {{ author: Actor, committer: Actor, message: string, tree: ShaUrl, url: string, comment_count: number }} InnerCommit */
/** @typedef {{ sha: string, node_id: string, commit: InnerCommit, url: string, html_url: string, parents: {sha: string, url: string, html_url: string}[] }} Commit */
/** @typedef {{ name: string, commit: ShaUrl, protected: boolean }} ShortBranch */
/** @typedef {{ name: string, commit: Commit, protected: boolean }} Branch */
/** @typedef {{ ref: string, node_id: string, url: string, object: { sha: string, type: string, url: string } }} Ref */
/** @typedef {{ path: string, mode: string, type: 'blob'|'tree'|'commit', sha: string, size?: number, url?: string }} TreeEntry */
/** @typedef {{ sha: string, url: string, tree: TreeEntry[], truncated: boolean }} Tree */
/** @typedef {{ sha: string, node_id: string, size: number, url: string, content: string, encoding: string }} Blob */
/** @typedef {{ sha: string|null, filename: string, status: string, additions: number, deletions: number, changes: number, patch?: string, previous_filename?: string }} FileChange */
/** @typedef {{ status: string, ahead_by: number, behind_by: number, total_commits: number, base_commit: Commit, merge_base_commit: Commit, commits: Commit[], files?: FileChange[] }} Comparison */
/** @typedef {{ id: number, tag_name: string, target_commitish: string, name: string|null, body: string|null, draft: boolean, prerelease: boolean, created_at: string, published_at: string|null, html_url: string, tarball_url: string|null, zipball_url: string|null }} Release */
/** @typedef {{ id: number, name: string, full_name: string, description: string|null, private: boolean, default_branch: string, html_url: string, owner: { login: string }, visibility?: string }} Repo */

/** Error carrying the HTTP status and the legacy `{message, documentation_url, status}` body. */
export class ApiError extends Error {
  /**
   * @param {number} status 0 for network failures
   * @param {string} message
   * @param {string|undefined} documentationUrl
   */
  constructor(status, message, documentationUrl) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.documentationUrl = documentationUrl;
  }
}

/**
 * Read the `X-RateLimit-*` headers; missing or malformed ones are null.
 * @param {Headers} h
 * @returns {RateLimit}
 */
export function parseRateLimit(h) {
  /** @param {string} n */
  const num = (n) => {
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

/**
 * Build an ApiError from a failed response, tolerating non-JSON bodies.
 * @param {number} status
 * @param {string} text
 */
export function errorFromBody(status, text) {
  try {
    const b = /** @type {Partial<LegacyErrorBody>} */ (JSON.parse(text));
    if (b && typeof b.message === 'string') return new ApiError(status, b.message, b.documentation_url);
  } catch { /* not JSON */ }
  return new ApiError(status, text.trim() || `HTTP ${status}`, undefined);
}

/** Percent-encode each path segment but keep the slashes (ref names, paths). */
export const encPath = (/** @type {string} */ p) => p.split('/').map(encodeURIComponent).join('/');

/**
 * Decode a base64 blob to text. Returns null for binary content (contains NUL).
 * @param {string} b64
 */
export function decodeBlob(b64) {
  const bin = atob(b64.replace(/\s/g, ''));
  const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
  if (bytes.includes(0)) return null;
  return new TextDecoder('utf-8').decode(bytes);
}

/**
 * @typedef {object} ClientOptions
 * @property {string} [base] URL prefix, default `/api` (the dev proxy).
 * @property {() => string|null} [getToken]
 * @property {typeof fetch} [fetch]
 * @property {(r: RateLimit) => void} [onRateLimit]
 * @property {(e: ApiError) => void} [onUnauthorized]
 */

export class Client {
  /** @param {ClientOptions} [opts] */
  constructor(opts = {}) {
    this.base = opts.base ?? '/api';
    this.getToken = opts.getToken ?? (() => null);
    /** @type {typeof fetch} */
    this.fetchImpl = opts.fetch ?? ((input, init) => fetch(input, init));
    this.onRateLimit = opts.onRateLimit ?? (() => {});
    this.onUnauthorized = opts.onUnauthorized ?? (() => {});
  }

  /**
   * GET a JSON resource. Throws ApiError on network, HTTP or parse failure.
   * @template T
   * @param {string} path
   * @returns {Promise<T>}
   */
  async get(path) {
    /** @type {Record<string,string>} */
    const headers = { Accept: 'application/json' };
    const t = this.getToken();
    if (t) headers.Authorization = `token ${t}`;
    let res;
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
      return /** @type {T} */ (JSON.parse(text));
    } catch {
      throw new ApiError(res.status, 'Invalid JSON in response', undefined);
    }
  }

  /** @param {number|string} id @returns {Promise<Repo>} */
  repo(id) { return this.get(`/repositories/${id}`); }
  /** @param {number|string} id @param {number} [page] @returns {Promise<ShortBranch[]>} */
  branches(id, page = 1) { return this.get(`/repositories/${id}/branches?per_page=100&page=${page}`); }
  /** @param {number|string} id @param {string} name @returns {Promise<Branch>} */
  branch(id, name) { return this.get(`/repositories/${id}/branches/${encPath(name)}`); }
  /** @param {number|string} id @param {string} [prefix] e.g. `tags` or `heads` @returns {Promise<Ref[]>} */
  refs(id, prefix = '') { return this.get(`/repositories/${id}/git/matching-refs/${encPath(prefix)}`); }
  /** @param {number|string} id @param {string} sha @returns {Promise<Tree>} */
  tree(id, sha) { return this.get(`/repositories/${id}/git/trees/${encodeURIComponent(sha)}`); }
  /** @param {number|string} id @param {string} sha @returns {Promise<Blob>} */
  blob(id, sha) { return this.get(`/repositories/${id}/git/blobs/${encodeURIComponent(sha)}`); }
  /** @param {number|string} id @param {string} base @param {string} head @returns {Promise<Comparison>} */
  compare(id, base, head) { return this.get(`/repositories/${id}/compare/${encPath(base)}...${encPath(head)}`); }
  /** @param {number|string} id @param {number} [page] @returns {Promise<Release[]>} */
  releases(id, page = 1) { return this.get(`/repositories/${id}/releases?per_page=30&page=${page}`); }
}
