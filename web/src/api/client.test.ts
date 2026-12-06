// API client unit tests (Vitest), with a fake fetch. Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';
import { Buffer } from 'node:buffer';
import { Client, ApiError, parseRateLimit, errorFromBody, encPath, decodeBlob } from './client';
import type { FetchLike, RateLimit } from './index';

type Call = { url: string; init: { headers: Record<string, string> } };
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
  const repo = await c.repo(7);
  assert.equal(repo.default_branch, 'main');
  assert.equal(f.calls[0]!.url, '/api/repositories/7');
  assert.equal(f.calls[0]!.init.headers.Authorization, 'token abc');
});

test('omits Authorization without a token', async () => {
  const f = fakeFetch(200, []);
  await new Client({ fetch: f }).branches(1);
  assert.equal(f.calls[0]!.init.headers.Authorization, undefined);
});

test('legacy error body becomes ApiError; 401 calls onUnauthorized', async () => {
  const f = fakeFetch(401, { message: 'Bad credentials', documentation_url: 'https://docs/rest', status: '401' });
  let seen: ApiError | null = null as ApiError | null;
  const c = new Client({ fetch: f, getToken: () => 'x', onUnauthorized: (e) => { seen = e; } });
  await assert.rejects(c.repo(1), (e: unknown) => e instanceof ApiError && e.status === 401 && e.message === 'Bad credentials' && e.documentationUrl === 'https://docs/rest');
  assert.equal(seen?.message, 'Bad credentials');
});

test('non-JSON error body falls back to text or status', () => {
  assert.equal(errorFromBody(502, 'upstream down').message, 'upstream down');
  assert.equal(errorFromBody(500, '').message, 'HTTP 500');
  assert.equal(errorFromBody(404, '{"x":1}').message, '{"x":1}');
});

test('network failure is ApiError with status 0', async () => {
  const c = new Client({ fetch: async () => { throw new TypeError('refused'); } });
  await assert.rejects(c.repo(1), (e: unknown) => e instanceof ApiError && e.status === 0 && /refused/.test(e.message));
});

test('invalid JSON on success is reported', async () => {
  await assert.rejects(new Client({ fetch: fakeFetch(200, 'nope') }).repo(1), /Invalid JSON/);
});

test('rate-limit headers are parsed and reported', async () => {
  const h = { 'X-RateLimit-Limit': '5000', 'X-RateLimit-Remaining': '4999', 'X-RateLimit-Used': '1', 'X-RateLimit-Reset': '1700000000', 'X-RateLimit-Resource': 'core' };
  let rl: RateLimit | null = null;
  await new Client({ fetch: fakeFetch(200, [], h), onRateLimit: (r) => { rl = r; } }).releases(3);
  assert.deepEqual(rl, { limit: 5000, remaining: 4999, used: 1, reset: 1700000000, resource: 'core' });
  assert.deepEqual(parseRateLimit(new Headers({ 'X-RateLimit-Limit': 'abc' })).limit, null);
});

test('no rate-limit callback when headers absent', async () => {
  let called = false;
  await new Client({ fetch: fakeFetch(200, []), onRateLimit: () => { called = true; } }).refs(1);
  assert.equal(called, false);
});

test('paths encode segments but keep slashes', async () => {
  const f = fakeFetch(200, {});
  const c = new Client({ fetch: f, base: '' });
  await c.compare(1, 'main', 'feature/a b');
  await c.branch(1, 'release/1.0');
  await c.refs(1, 'tags');
  assert.equal(f.calls[0]!.url, '/repositories/1/compare/main...feature/a%20b');
  assert.equal(f.calls[1]!.url, '/repositories/1/branches/release/1.0');
  assert.equal(f.calls[2]!.url, '/repositories/1/git/matching-refs/tags');
  assert.equal(encPath('a/#/c'), 'a/%23/c');
});

test('decodeBlob handles utf-8, newlines and binary', () => {
  assert.equal(decodeBlob(Buffer.from('héllo\n').toString('base64').replace(/(.{4})/g, '$1\n')), 'héllo\n');
  assert.equal(decodeBlob(Buffer.from([0x50, 0x00, 0x01]).toString('base64')), null);
});
