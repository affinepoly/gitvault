// Issue client and search-query helpers (Vitest), with a fake fetch. Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';
import { Client } from './client';
import type { FetchLike } from './index';
import { countIssues, createComment, listAllTimeline, listIssues, parseQuery, qualifierValues, setQualifier, setStateQualifier, tokenize, updateIssue } from './issues';
import { parseLinks, qs, repoBase } from './http';

type Call = { url: string; init: { headers: Record<string, string>; method?: string; body?: string } };

function fakeFetch(responses: Array<{ status?: number; body: unknown; headers?: Record<string, string> }>) {
  const calls: Call[] = [];
  let i = 0;
  const f: FetchLike = async (url, init) => {
    calls.push({ url, init: init as Call['init'] });
    const r = responses[Math.min(i++, responses.length - 1)]!;
    return new Response(JSON.stringify(r.body), { status: r.status ?? 200, headers: r.headers ?? {} });
  };
  return Object.assign(f, { calls });
}

test('qs drops empty values; repoBase encodes segments', () => {
  assert.equal(qs({ a: 1, b: '', c: null, d: undefined, e: 'x y' }), '?a=1&e=x+y');
  assert.equal(qs({}), '');
  assert.equal(repoBase('o w', 'r/x'), '/repos/o%20w/r%2Fx');
});

test('parseLinks reads page numbers of every rel', () => {
  const h = '</api/repos/o/r/issues?page=2&per_page=1>; rel="next", </api/repos/o/r/issues?page=9&per_page=1>; rel="last"';
  assert.deepEqual(parseLinks(h), { next: 2, last: 9 });
  assert.deepEqual(parseLinks(null), {});
});

test('listIssues maps params to the query string and parses Link', async () => {
  const f = fakeFetch([{ body: [{ number: 1 }], headers: { Link: '</x?page=3>; rel="last"' } }]);
  const c = new Client({ fetch: f, getToken: () => 'tok' });
  const page = await listIssues(c, 'o', 'r', { state: 'closed', labels: 'bug', per_page: 25, page: 2 });
  assert.equal(page.items.length, 1);
  assert.equal(page.links.last, 3);
  const url = new URL(f.calls[0]!.url, 'http://x');
  assert.equal(url.pathname, '/api/repos/o/r/issues');
  assert.equal(url.searchParams.get('state'), 'closed');
  assert.equal(url.searchParams.get('labels'), 'bug');
  assert.equal(f.calls[0]!.init.headers.Authorization, 'token tok');
});

test('countIssues uses the last page of a per_page=1 request', async () => {
  const f = fakeFetch([{ body: [{}], headers: { Link: '</x?page=2&per_page=1>; rel="next", </x?page=17&per_page=1>; rel="last"' } }]);
  assert.equal(await countIssues(new Client({ fetch: f }), 'o', 'r', { state: 'open' }), 17);
  assert.match(f.calls[0]!.url, /per_page=1/);
  const single = fakeFetch([{ body: [{}] }]);
  assert.equal(await countIssues(new Client({ fetch: single }), 'o', 'r'), 1);
  const none = fakeFetch([{ body: [] }]);
  assert.equal(await countIssues(new Client({ fetch: none }), 'o', 'r'), 0);
});

test('writes send JSON with the right method', async () => {
  const f = fakeFetch([{ body: { number: 4, state: 'closed' } }, { status: 201, body: { id: 9, body: 'hi' } }]);
  const c = new Client({ fetch: f });
  await updateIssue(c, 'o', 'r', 4, { state: 'closed', state_reason: 'not_planned' });
  assert.equal(f.calls[0]!.init.method, 'PATCH');
  assert.deepEqual(JSON.parse(f.calls[0]!.init.body ?? ''), { state: 'closed', state_reason: 'not_planned' });
  assert.equal(f.calls[0]!.init.headers['Content-Type'], 'application/json');
  const comment = await createComment(c, 'o', 'r', 4, 'hi');
  assert.equal(comment.id, 9);
  assert.equal(f.calls[1]!.init.method, 'POST');
  assert.equal(f.calls[1]!.url, '/api/repos/o/r/issues/4/comments');
});

test('listAllTimeline follows rel="next"', async () => {
  const f = fakeFetch([
    { body: [{ id: 1, event: 'labeled' }], headers: { Link: '</x?page=2>; rel="next"' } },
    { body: [{ id: 2, event: 'closed' }] },
  ]);
  const items = await listAllTimeline(new Client({ fetch: f }), 'o', 'r', 3);
  assert.deepEqual(items.map((i) => i.id), [1, 2]);
  assert.equal(f.calls.length, 2);
});

test('tokenize keeps quoted values together', () => {
  assert.deepEqual(tokenize('is:issue label:"good first issue" fix'), ['is:issue', 'label:"good first issue"', 'fix']);
});

test('parseQuery maps qualifiers to REST parameters', () => {
  const p = parseQuery('is:issue state:closed label:bug label:"area: api" milestone:"v0.4" assignee:alice author:bob sort:comments-asc crash');
  assert.equal(p.params.state, 'closed');
  assert.equal(p.params.labels, 'bug,area: api');
  assert.equal(p.params.milestone, 'v0.4');
  assert.equal(p.params.assignee, 'alice');
  assert.equal(p.params.creator, 'bob');
  assert.equal(p.params.sort, 'comments');
  assert.equal(p.params.direction, 'asc');
  assert.equal(p.text, 'crash');
  assert.equal(parseQuery('no:assignee no:milestone').params.assignee, 'none');
  assert.equal(parseQuery('is:open').params.state, 'open');
});

test('setQualifier / setStateQualifier rewrite the query', () => {
  assert.equal(setQualifier('is:issue state:open', 'label', 'bug'), 'is:issue state:open label:bug');
  assert.equal(setQualifier('is:issue label:bug', 'label', 'area: web'), 'is:issue label:"area: web"');
  assert.equal(setQualifier('is:issue label:bug', 'label', 'x', true), 'is:issue label:bug label:x');
  assert.equal(setQualifier('is:issue label:bug', 'label', null), 'is:issue');
  assert.equal(setStateQualifier('is:issue state:open label:bug', 'closed'), 'is:issue state:closed label:bug');
  assert.deepEqual(qualifierValues('label:a label:"b c"', 'label'), ['a', 'b c']);
});
