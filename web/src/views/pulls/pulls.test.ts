// Pull request client, list and page logic, and mock routes (Vitest). Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';
import { Client } from '../../api/client';
import type { FetchLike } from '../../api/index';
import type { SimpleUser } from '../../api/issues';
import { countPulls, listPullCommits, listPullFiles, mergePull, reviewDecision, type Review } from '../../api/pulls';
import { USERS, makeEvent } from '../../api/mocks/fixtures';
import { PULLS, pullMockRoutes } from '../../api/mocks/pulls';
import { issues } from '../../api/mocks/issues';
import { pullRow } from '../../legacy/list-view-items-issues-prs/types';
import { accessibleReviewSummary, consolidatedReviewState } from '../../legacy/mergebox/review-state';
import { filterPullRows } from '../issues/list-filters';
import { buildPullEntries } from '../issues/timeline-entries';
import { defaultPullTitle, latestOpinionatedReviews, latestReviews, pullState } from './pull-state';
import { newPullPath } from '../issues/paths';

function fakeFetch(responses: Array<{ status?: number; body: unknown; headers?: Record<string, string> }>) {
  const calls: Array<{ url: string; init: { method?: string; body?: string } }> = [];
  let i = 0;
  const f: FetchLike = async (url, init) => {
    calls.push({ url, init: init as { method?: string; body?: string } });
    const r = responses[Math.min(i++, responses.length - 1)]!;
    return new Response(JSON.stringify(r.body), { status: r.status ?? 200, headers: r.headers ?? {} });
  };
  return Object.assign(f, { calls });
}

const review = (u: SimpleUser, state: string, id: number): Review =>
  ({ id, user: u, state, body: '', submitted_at: new Date(2026, 0, 1, 0, id).toISOString(), commit_id: 'x' }) as Review;

test('pull client: counts, merge body, commits stop on a short page, files follow Link', async () => {
  const count = fakeFetch([{ body: [{}], headers: { Link: '</x?page=7&per_page=1>; rel="last"' } }]);
  assert.equal(await countPulls(new Client({ fetch: count }), 'o', 'r', { state: 'closed' }), 7);
  assert.match(count.calls[0]!.url, /\/api\/repos\/o\/r\/pulls\?state=closed&per_page=1/);

  const merge = fakeFetch([{ body: { sha: 'abc', merged: true, message: 'ok' } }]);
  const res = await mergePull(new Client({ fetch: merge }), 'o', 'r', 5, { merge_method: 'squash' });
  assert.equal(res.merged, true);
  assert.equal(merge.calls[0]!.init.method, 'PUT');
  assert.equal(merge.calls[0]!.url, '/api/repos/o/r/pulls/5/merge');
  assert.deepEqual(JSON.parse(merge.calls[0]!.init.body ?? ''), { merge_method: 'squash' });

  const commits = fakeFetch([{ body: [{ sha: 'a' }, { sha: 'b' }] }]);
  assert.equal((await listPullCommits(new Client({ fetch: commits }), 'o', 'r', 5)).length, 2);
  assert.equal(commits.calls.length, 1);

  const files = fakeFetch([{ body: [{ filename: 'a' }], headers: { Link: '</x?page=2>; rel="next"' } }, { body: [{ filename: 'b' }] }]);
  assert.deepEqual((await listPullFiles(new Client({ fetch: files }), 'o', 'r', 5)).map((f) => f.filename), ['a', 'b']);
});

test('review decision and latest reviews per reviewer', () => {
  const { alice, bart, dana } = USERS;
  assert.equal(reviewDecision([review(alice, 'APPROVED', 1)]), 'APPROVED');
  assert.equal(reviewDecision([review(alice, 'APPROVED', 1), review(bart, 'CHANGES_REQUESTED', 2)]), 'CHANGES_REQUESTED');
  assert.equal(reviewDecision([review(bart, 'CHANGES_REQUESTED', 1), review(bart, 'APPROVED', 2)]), 'APPROVED');
  assert.equal(reviewDecision([review(bart, 'COMMENTED', 1)]), null);
  assert.equal(reviewDecision([review(bart, 'APPROVED', 1), review(bart, 'DISMISSED', 2)]), null);

  const rs = [review(alice, 'APPROVED', 1), review(alice, 'COMMENTED', 2), review(dana, 'COMMENTED', 3), review(bart, 'APPROVED', 4), review(bart, 'DISMISSED', 5)];
  assert.deepEqual(latestReviews(rs).map((r) => `${r.user?.login}:${r.state}`), ['alice-chen:APPROVED', 'dana-ramos:COMMENTED', 'bkowalski:DISMISSED']);
  assert.deepEqual(latestOpinionatedReviews(rs).map((r) => r.user?.login), ['alice-chen']);
});

test('pull state and merge box review state', () => {
  assert.equal(pullState({ merged: true, merged_at: 'x', state: 'closed', draft: false }), 'MERGED');
  assert.equal(pullState({ merged: false, merged_at: null, state: 'closed', draft: false }), 'CLOSED');
  assert.equal(pullState({ merged: false, merged_at: null, state: 'open', draft: true }), 'DRAFT');
  assert.equal(consolidatedReviewState([{ login: 'a', state: 'APPROVED' }], [], false), 'APPROVED');
  assert.equal(consolidatedReviewState([], [], true), 'REVIEW_REQUIRED');
  assert.equal(consolidatedReviewState([], ['a'], false), 'REVIEW_REQUESTED');
  assert.equal(consolidatedReviewState([{ login: 'a', state: 'APPROVED' }, { login: 'b', state: 'CHANGES_REQUESTED' }], [], false), 'CHANGES_REQUESTED');
  assert.equal(consolidatedReviewState([], [], false), null);
  assert.equal(accessibleReviewSummary([{ login: 'a', state: 'APPROVED' }, { login: 'b', state: 'APPROVED' }]), '2 approving reviews');
  assert.equal(accessibleReviewSummary([{ login: 'a', state: 'CHANGES_REQUESTED' }, { login: 'b', state: 'APPROVED' }]), '1 change requested, 1 approving review');
  assert.equal(accessibleReviewSummary([]), 'No applicable reviews submitted');
});

test('pull timeline merges reviews and groups consecutive commits by author', () => {
  const mp = PULLS.find((p) => p.pull.number === 48)!;
  const label = makeEvent('labeled', USERS.dana, 30, { label: { name: 'x', color: '000000' } });
  const entries = buildPullEntries([label], mp.reviews, mp.commits);
  const kinds = entries.map((e) => (e.kind === 'commits' ? `commits:${e.commits.length}` : e.kind));
  // commits at 29h and 20h group; the review at 18h splits them from the commit at 3h.
  assert.deepEqual(kinds, ['labels', 'commits:2', 'review', 'commits:1', 'review']);
});

test('pull timeline skips the server timeline copies of commits and reviews, which carry no created_at', () => {
  const mp = PULLS.find((p) => p.pull.number === 48)!;
  const label = makeEvent('labeled', USERS.dana, 30, { label: { name: 'x', color: '000000' } });
  // What the server sends for a pull request: committed (author.date only), reviewed
  // (submitted_at) and line-commented entries, none with created_at.
  const serverCopies = [
    { event: 'committed', sha: 'abc', author: { name: 'dana', email: 'd@x', date: '2026-12-06T10:00:00Z' } },
    { event: 'reviewed', id: 9, state: 'commented', submitted_at: '2026-12-06T11:00:00Z' },
    { event: 'line-commented', comments: [] },
  ] as unknown as Parameters<typeof buildPullEntries>[0];
  const entries = buildPullEntries([label, ...serverCopies], mp.reviews, mp.commits);
  const kinds = entries.map((e) => (e.kind === 'commits' ? `commits:${e.commits.length}` : e.kind));
  assert.deepEqual(kinds, ['labels', 'commits:2', 'review', 'commits:1', 'review']);
});

test('pull rows take labels and assignees from the issue side; page filters apply', () => {
  const mp = PULLS.find((p) => p.pull.number === 46)!;
  const issue = issues.find((i) => i.number === 46);
  const row = pullRow(mp.pull, '/x', (t) => t, issue, 'CHANGES_REQUESTED');
  assert.equal(row.state, 'OPEN');
  assert.deepEqual(row.labels.map((l) => l.name).sort(), ['area: api', 'bug']);
  assert.equal(row.reviewDecision, 'CHANGES_REQUESTED');
  assert.equal(filterPullRows([row], { labels: 'bug' }, '').length, 1);
  assert.equal(filterPullRows([row], { labels: 'docs' }, '').length, 0);
  assert.equal(filterPullRows([row], { creator: 'BKOWALSKI' }, 'squash').length, 1);
  assert.equal(filterPullRows([row], { assignee: 'none' }, '').length, 0);
  const merged = pullRow(PULLS.find((p) => p.pull.number === 45)!.pull, '#', (t) => t);
  assert.equal(merged.state, 'MERGED');
});

const call = async (method: string, path: string, body?: unknown) => {
  for (const r of pullMockRoutes) {
    const m = r.method === method ? (path.split('?')[0] ?? '').match(r.path) : null;
    if (m) return r.handler(m, new URL(`http://x/api${path}`), body === undefined ? undefined : { method, body: JSON.stringify(body) });
  }
  throw new Error(`no mock for ${method} ${path}`);
};

test('mock merge closes the pull request and its issue; drafts and closed pulls refuse', async () => {
  const draft = await call('PUT', '/repos/affinepoly/gitvault/pulls/47/merge', {});
  assert.equal(draft.status, 405);
  const ok = await call('PUT', '/repos/affinepoly/gitvault/pulls/43/merge', { merge_method: 'squash' });
  assert.equal((ok.body as { merged: boolean }).merged, true);
  const pull = (await call('GET', '/repos/affinepoly/gitvault/pulls/43')).body as { state: string; merged: boolean };
  assert.equal(pull.state, 'closed');
  assert.equal(pull.merged, true);
  assert.equal(issues.find((i) => i.number === 43)?.state, 'closed');
  const list = (await call('GET', '/repos/affinepoly/gitvault/pulls?state=open')).body as Array<{ number: number; merged?: boolean }>;
  assert.ok(!list.some((p) => p.number === 43));
  assert.ok(list.every((p) => p.merged === undefined), 'list bodies omit the full fields');
  const own = await call('POST', '/repos/affinepoly/gitvault/pulls/46/reviews', { event: 'APPROVE' });
  assert.equal(own.status ?? 200, 200);
});

test('new pull request defaults: title from the single commit or the branch name; composer path', () => {
  assert.equal(defaultPullTitle('feature/fix-merged_event', [{ commit: { message: 'a' } }, { commit: { message: 'b' } }]), 'Fix merged event');
  assert.equal(defaultPullTitle('x', [{ commit: { message: 'Bump vite\n\nbody' } }]), 'Bump vite');
  assert.equal(newPullPath('o', 'r', 'main', 'a/b'), '/o/r/pull/new?base=main&head=a%2Fb');
  assert.equal(newPullPath('o', 'r'), '/o/r/pull/new');
});
