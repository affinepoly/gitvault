// The pending review flow of the review mocks, through the mock router (Vitest). Run: npm test
import { expect, test } from 'vitest';

import { findMockRoute, type MockResponse } from '../../mock';
import type { Review } from '../pulls';
import type { ReviewComment } from '../review-comments';
import { buildThreads } from '../../views/pulls/review-threads';
import { registerReviewMocks } from './reviews';
import { pullMockRoutes } from './pulls';
import { registerMockRoutes } from '../../mock';

registerReviewMocks();
registerMockRoutes(pullMockRoutes);

const P = '/repos/affinepoly/gitvault/pulls';
async function call<T>(method: string, path: string, body?: unknown): Promise<{ status: number; body: T }> {
  const url = new URL(`http://x${path}`);
  const found = findMockRoute(method, url.pathname);
  if (!found) throw new Error(`no route ${method} ${path}`);
  const r = (await found.route.handler(found.match, url, body === undefined ? undefined : { body: JSON.stringify(body) })) as MockResponse;
  return { status: r.status, body: r.body as T };
}

test('seeded threads: a reply, a resolved range and an outdated comment on #48', async () => {
  const { body } = await call<ReviewComment[]>('GET', `${P}/48/comments?per_page=100`);
  const threads = buildThreads(body);
  expect(threads.length).toBe(3);
  expect(threads.map((t) => [t.comments.length, t.isResolved, t.isOutdated])).toEqual([
    [2, false, false],
    [1, true, false],
    [1, false, true],
  ]);
});

test('start a pending review, add a reply to it, submit it with REQUEST_CHANGES', async () => {
  const head = 'x';
  const started = await call<Review>('POST', `${P}/48/reviews`, { commit_id: head, comments: [{ path: 'web/src/views/pulls/MergeBox.tsx', line: 10, side: 'RIGHT', start_line: 7, body: 'range' }] });
  expect(started.body.state).toBe('PENDING');
  // Pending comments are not listed with the submitted ones…
  const before = await call<ReviewComment[]>('GET', `${P}/48/comments?per_page=100`);
  expect(before.body.some((c) => c.body === 'range')).toBe(false);
  // …but with the review.
  const own = await call<ReviewComment[]>('GET', `${P}/48/reviews/${started.body.id}/comments?per_page=100`);
  expect(own.body.map((c) => [c.body, c.start_line, c.line])).toEqual([['range', 7, 10]]);

  const root = before.body[0]!;
  const reply = await call<ReviewComment>('POST', `${P}/48/comments`, { body: 'me too', in_reply_to: root.id, pull_request_review_id: started.body.id });
  expect(reply.status).toBe(201);
  expect(reply.body.in_reply_to_id).toBe(root.id);

  // A single comment is refused while a review is pending.
  const single = await call('POST', `${P}/48/comments`, { body: 'x', path: 'web/src/views/pulls/MergeBox.tsx', line: 6, side: 'RIGHT' });
  expect(single.status).toBe(422);

  const empty = await call('POST', `${P}/48/reviews/${started.body.id}/events`, { event: 'REQUEST_CHANGES', body: '' });
  expect(empty.status).toBe(422);
  const done = await call<Review>('POST', `${P}/48/reviews/${started.body.id}/events`, { event: 'REQUEST_CHANGES', body: 'please' });
  expect(done.body.state).toBe('CHANGES_REQUESTED');
  const after = await call<ReviewComment[]>('GET', `${P}/48/comments?per_page=100`);
  expect(after.body.filter((c) => c.pull_request_review_id === started.body.id).length).toBe(2);
});

test('discarding a pending review drops its comments; resolution toggles the whole thread', async () => {
  const started = await call<Review>('POST', `${P}/46/reviews`, { comments: [{ path: 'crates/domain/gitvault-timeline/src/events.rs', line: 121, side: 'RIGHT', body: 'draft' }] });
  await call('DELETE', `${P}/46/reviews/${started.body.id}`);
  const rows = await call<ReviewComment[]>('GET', `${P}/46/reviews/${started.body.id}/comments`);
  expect(rows.status).toBe(404);

  const list = (await call<ReviewComment[]>('GET', `${P}/46/comments?per_page=100`)).body;
  await call('PUT', `/repos/affinepoly/gitvault/pulls/comments/${list[0]!.id}/resolution`);
  expect(buildThreads((await call<ReviewComment[]>('GET', `${P}/46/comments?per_page=100`)).body)[0]?.isResolved).toBe(true);
  await call('DELETE', `/repos/affinepoly/gitvault/pulls/comments/${list[0]!.id}/resolution`);
  expect(buildThreads((await call<ReviewComment[]>('GET', `${P}/46/comments?per_page=100`)).body)[0]?.isResolved).toBe(false);
});
