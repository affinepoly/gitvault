// Dot segments and the API-base guard (UI fuzzer finding 1: the token was sent outside /api).
import { test } from 'vitest';
import assert from 'node:assert/strict';

import { ApiError, Client, apiUrl, encPath, pathSeg, repoBase, type FetchLike } from './client';
import { repoBase as httpRepoBase, request, seg, send } from './http';
import { user } from './users';
import { hasDotSegment } from '../app/navigation';

test('path encoders refuse ., .. and empty segments', () => {
  for (const bad of ['', '.', '..']) {
    assert.throws(() => pathSeg(bad), (e: unknown) => e instanceof ApiError && e.status === 404);
    assert.throws(() => seg(bad), ApiError);
    assert.throws(() => repoBase({ owner: bad, repo: 'x' }), ApiError);
    assert.throws(() => httpRepoBase('x', bad), ApiError);
  }
  for (const bad of ['..', 'a/../b', 'a//b', 'a/', './a']) assert.throws(() => encPath(bad), ApiError, bad);
  assert.equal(encPath(''), '');
  assert.equal(pathSeg('%2e%2e'), '%252e%252e');
  assert.equal(pathSeg('...'), '...');
  assert.equal(pathSeg(42), '42');
  assert.equal(encPath('feature/a b'), 'feature/a%20b');
});

test('apiUrl refuses URLs that resolve outside the API base', () => {
  assert.equal(apiUrl('/api', '/repos/dev/hello'), '/api/repos/dev/hello');
  assert.equal(apiUrl('/api', ''), '/api');
  assert.equal(apiUrl('http://h:1/api', '/user'), 'http://h:1/api/user');
  for (const p of ['/../branches', '/repos/../../x', '/%2e%2e/x', '/..', 'x/y']) {
    assert.throws(() => apiUrl('/api', p), ApiError, p);
  }
  assert.throws(() => apiUrl('http://h:1/api', '/../x'), ApiError);
});

test('no request (and so no token) leaves the API: get, request() and send()', async () => {
  const calls: string[] = [];
  const f: FetchLike = async (url) => {
    calls.push(url);
    return new Response('{}');
  };
  const c = new Client({ fetch: f, getToken: () => 'secret' });
  await assert.rejects(c.get('/../branches'), ApiError);
  await assert.rejects(request(c, 'GET', '/repos/../../'), ApiError);
  // Path builders throw before any promise exists (useAsync turns that into its error state).
  await assert.rejects(async () => c.repo({ owner: '..', repo: '..' }), ApiError);
  await assert.rejects(async () => user(c, '..'), (e: unknown) => e instanceof ApiError && e.status === 404);
  assert.deepEqual(calls, []);
  let sent = 0;
  const orig = globalThis.fetch;
  globalThis.fetch = (async () => {
    sent++;
    return new Response('{}');
  }) as typeof fetch;
  try {
    await assert.rejects(send(c, 'POST', '/../x', {}), ApiError);
  } finally {
    globalThis.fetch = orig;
  }
  assert.equal(sent, 0);
});

test('dot segments in a route render not-found', () => {
  assert.equal(hasDotSegment('/%2e%2e/compare'), true);
  assert.equal(hasDotSegment('/dev/../x'), true);
  assert.equal(hasDotSegment('/dev/./x'), true);
  assert.equal(hasDotSegment('/dev/hello/blob/main/.github/x'), false);
  assert.equal(hasDotSegment('/dev/hello/compare/a...b'), false);
  assert.equal(hasDotSegment('/%zz'), false);
});
