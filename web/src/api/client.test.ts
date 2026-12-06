// API client unit tests (Vitest), with a fake fetch. Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';
import { Buffer } from 'node:buffer';
import { Client, ApiError, parseRateLimit, errorFromBody, errorDetailText, encPath, decodeBlob, lastPage } from './client';
import type { FetchLike, RateLimit } from './index';
import { request } from './http';

const R = { owner: 'dev', repo: 'hello' };

type Call = { url: string; init: { headers: Record<string, string>; cache?: RequestCache } };
type FakeFetch = FetchLike & { calls: Call[] };

/** A fake fetch that records calls and returns a canned response. */
function fakeFetch(status: number, body: unknown, headers: Record<string, string> = {}): FakeFetch {
  const calls: Call[] = [];
  const f: FetchLike = async (url, init) => {
    calls.push({ url, init });
    return new Response(typeof body === 'string' ? body : JSON.stringify(body), { status, headers });
  };
  return Object.assign(f, { calls });
}

test('sends the token scheme and parses JSON', async () => {
  const f = fakeFetch(200, { id: 7, name: 'r', default_branch: 'main' });
  const c = new Client({ fetch: f, getToken: () => 'abc' });
  const repo = await c.repoById(7);
  assert.equal(repo.default_branch, 'main');
  assert.equal(f.calls[0]!.url, '/api/repositories/7');
  assert.equal(f.calls[0]!.init.headers.Authorization, 'token abc');
});

test('omits Authorization without a token', async () => {
  const f = fakeFetch(200, []);
  await new Client({ fetch: f }).branches(R);
  assert.equal(f.calls[0]!.init.headers.Authorization, undefined);
});

test('legacy error body becomes ApiError; 401 calls onUnauthorized', async () => {
  const f = fakeFetch(401, { message: 'Bad credentials', documentation_url: 'https://docs/rest', status: '401' });
  let seen: ApiError | null = null as ApiError | null;
  const c = new Client({ fetch: f, getToken: () => 'x', onUnauthorized: (e) => { seen = e; } });
  await assert.rejects(c.repo(R), (e: unknown) => e instanceof ApiError && e.status === 401 && e.message === 'Bad credentials' && e.documentationUrl === 'https://docs/rest');
  assert.equal(seen?.message, 'Bad credentials');
});

test('non-JSON error body falls back to text or status', () => {
  assert.equal(errorFromBody(502, 'upstream down').message, 'upstream down');
  assert.equal(errorFromBody(500, '').message, 'HTTP 500');
  assert.equal(errorFromBody(404, '{"x":1}').message, '{"x":1}');
});

test('network failure is ApiError with status 0', async () => {
  const c = new Client({ fetch: async () => { throw new TypeError('refused'); } });
  await assert.rejects(c.repo(R), (e: unknown) => e instanceof ApiError && e.status === 0 && /refused/.test(e.message));
});

test('invalid JSON on success is reported', async () => {
  await assert.rejects(new Client({ fetch: fakeFetch(200, 'nope') }).repo(R), /Invalid JSON/);
});

test('rate-limit headers are parsed and reported', async () => {
  const h = { 'X-RateLimit-Limit': '5000', 'X-RateLimit-Remaining': '4999', 'X-RateLimit-Used': '1', 'X-RateLimit-Reset': '1700000000', 'X-RateLimit-Resource': 'core' };
  let rl: RateLimit | null = null;
  await new Client({ fetch: fakeFetch(200, [], h), onRateLimit: (r) => { rl = r; } }).releases(R);
  assert.deepEqual(rl, { limit: 5000, remaining: 4999, used: 1, reset: 1700000000, resource: 'core' });
  assert.deepEqual(parseRateLimit(new Headers({ 'X-RateLimit-Limit': 'abc' })).limit, null);
});

test('no rate-limit callback when headers absent', async () => {
  let called = false;
  await new Client({ fetch: fakeFetch(200, []), onRateLimit: () => { called = true; } }).refs(R);
  assert.equal(called, false);
});

test('paths encode segments but keep slashes', async () => {
  const f = fakeFetch(200, {});
  const c = new Client({ fetch: f, base: '' });
  await c.compare(R, 'main', 'feature/a b');
  await c.branch(R, 'release/1.0');
  await c.refs(R, 'tags');
  await c.repo({ owner: 'o w', repo: 'r#' });
  assert.equal(f.calls[0]!.url, '/repos/dev/hello/compare/main...feature/a%20b');
  assert.equal(f.calls[1]!.url, '/repos/dev/hello/branches/release/1.0');
  assert.equal(f.calls[2]!.url, '/repos/dev/hello/git/matching-refs/tags');
  assert.equal(f.calls[3]!.url, '/repos/o%20w/r%23');
  assert.equal(encPath('a/#/c'), 'a/%23/c');
});

test('decodeBlob handles utf-8, newlines and binary', () => {
  assert.equal(decodeBlob(Buffer.from('héllo\n').toString('base64').replace(/(.{4})/g, '$1\n')), 'héllo\n');
  assert.equal(decodeBlob(Buffer.from([0x50, 0x00, 0x01]).toString('base64')), null);
});

test('commit count comes from the Link header', async () => {
  const link = '<http://h/api/repositories/1/commits?per_page=1&page=2>; rel="next", <http://h/api/repositories/1/commits?per_page=1&page=42>; rel="last"';
  const f = fakeFetch(200, [{ sha: 'a' }], { Link: link });
  const { total } = await new Client({ fetch: f, base: '' }).commits(R, { sha: 'main', path: 'src/a b' });
  assert.equal(total, 42);
  assert.equal(f.calls[0]!.url, '/repos/dev/hello/commits?sha=main&path=src%2Fa+b&per_page=1');
  assert.equal(lastPage(null, 1, 1), 1);
  assert.equal(lastPage(null, 0, 1), 0);
  assert.equal(lastPage(link, 1, 30), null);
});

test('concurrent identical GETs share one fetch; SHA objects are cached', async () => {
  const f = fakeFetch(200, { sha: 'x' });
  const c = new Client({ fetch: f, base: '' });
  const sha = 'a'.repeat(40);
  await Promise.all([c.branches(R), c.branches(R)]);
  assert.equal(f.calls.length, 1);
  await c.branches(R); // TTL 0: fetched again once settled
  assert.equal(f.calls.length, 2);
  await c.tree(R, sha);
  await c.tree(R, sha);
  assert.equal(f.calls.length, 3);
  c.clearCache();
  await c.tree(R, sha);
  assert.equal(f.calls.length, 4);
});

test('failed responses are not cached', async () => {
  const f = fakeFetch(500, { message: 'boom' });
  const c = new Client({ fetch: f, base: '', cacheTtlMs: 60_000 });
  await assert.rejects(c.repo(R));
  await assert.rejects(c.repo(R));
  assert.equal(f.calls.length, 2);
});

test('GETs revalidate with the server instead of using a stale browser cache', async () => {
  const f = fakeFetch(200, []);
  await new Client({ fetch: f }).branches(R);
  assert.equal(f.calls[0]!.init.cache, 'no-cache');
});

test('request(): GET revalidates, a write drops the in-memory cache', async () => {
  const f = fakeFetch(200, []);
  const c = new Client({ fetch: f, cacheTtlMs: 60_000 });
  await c.branches(R);
  await c.branches(R);
  assert.equal(f.calls.length, 1, 'second read served from memory');
  await request(c, 'GET', '/repos/dev/hello/issues');
  assert.equal(f.calls[1]!.init.cache, 'no-cache');
  await request(c, 'PATCH', '/repos/dev/hello', { name: 'x' });
  assert.equal(f.calls[2]!.init.cache, undefined);
  await c.branches(R);
  assert.equal(f.calls.length, 4, 'read after a write goes to the server');
});

test('error messages include the server\'s errors details', () => {
  const own = errorFromBody(422, JSON.stringify({ message: 'Unprocessable Entity', errors: ['Can not approve your own pull request'] }));
  assert.equal(own.message, 'Unprocessable Entity: Can not approve your own pull request');
  assert.deepEqual(own.details, ['Can not approve your own pull request']);
  const v = errorFromBody(422, JSON.stringify({ message: 'Validation Failed', errors: [{ message: 'commit_id is not part of the pull request', resource: 'PullRequestReviewComment', field: 'commit_id', code: 'invalid' }] }));
  assert.equal(v.message, 'Validation Failed: commit_id is not part of the pull request');
  assert.equal(errorDetailText({ resource: 'Issue', field: 'title', code: 'missing_field' }), 'Issue title is missing');
  assert.equal(errorFromBody(422, JSON.stringify({ message: 'Invalid request.' })).message, 'Invalid request.');
});
