import { describe, expect, test } from 'vitest';

import type { Review } from '../../api/pulls';
import type { ReviewComment } from '../../api/review-comments';
import { anchorFromHunk, buildThreads, conversationReviews, hunkPreview, threadsOfConversationReview, lineKey, pendingComments, threadRowCount, threadsByLine, threadsOfReview } from './review-threads';

let n = 0;
function c(over: Partial<ReviewComment>): ReviewComment {
  n++;
  return {
    id: n,
    pull_request_review_id: 1,
    user: { login: 'bart', id: 2 },
    body: `comment ${n}`,
    path: 'a.ts',
    position: 3,
    line: 10,
    side: 'RIGHT',
    diff_hunk: '@@ -1,3 +1,4 @@\n a\n+b\n c',
    commit_id: 'x',
    original_commit_id: 'x',
    created_at: `2026-01-01T00:00:${String(n).padStart(2, '0')}Z`,
    updated_at: '',
    html_url: '',
    author_association: 'COLLABORATOR',
    ...over,
  } as ReviewComment;
}

describe('buildThreads', () => {
  test('groups replies under their root, oldest first, following reply chains', () => {
    const root = c({});
    const reply = c({ in_reply_to_id: root.id, pull_request_review_id: 2 });
    const nested = c({ in_reply_to_id: reply.id, pull_request_review_id: 3 });
    const other = c({ line: 20 });
    const threads = buildThreads([nested, other, reply, root]);
    expect(threads.map((t) => t.id)).toEqual([root.id, other.id]);
    expect(threads[0]?.comments.map((x) => x.id)).toEqual([root.id, reply.id, nested.id]);
  });

  test('marks pending comments of the pending review and the thread that holds them', () => {
    const root = c({});
    const pending = c({ in_reply_to_id: root.id, pull_request_review_id: 99 });
    const [t] = buildThreads([root], [pending], 99);
    expect(t?.hasPending).toBe(true);
    expect(t?.comments.map((x) => x.isPending)).toEqual([false, true]);
    expect(pendingComments([t!]).map((p) => p.comment.id)).toEqual([pending.id]);
  });

  test('outdated threads use the original lines and are not placed on a diff row', () => {
    const t = buildThreads([c({ position: null, line: null, original_line: 7, original_start_line: 5 })]);
    expect(t[0]).toMatchObject({ isOutdated: true, line: 7, startLine: 5 });
    expect(threadsByLine(t).size).toBe(0);
  });

  test('resolution comes from any comment of the thread', () => {
    const root = c({});
    const reply = c({ in_reply_to_id: root.id, resolved: true, resolved_by: { login: 'dana', id: 4 } });
    const [t] = buildThreads([root, reply]);
    expect(t).toMatchObject({ isResolved: true, resolvedBy: 'dana' });
  });

  test('threadsByLine keys by path, side and end line; threadsOfReview by the first comment', () => {
    const a = c({ line: 4, side: 'LEFT', pull_request_review_id: 5 });
    const b = c({ line: 4, side: 'RIGHT', pull_request_review_id: 6 });
    const threads = buildThreads([a, b]);
    const map = threadsByLine(threads);
    expect(map.get(lineKey('a.ts', 'LEFT', 4))?.[0]?.id).toBe(a.id);
    expect(map.get(lineKey('a.ts', 'RIGHT', 4))?.[0]?.id).toBe(b.id);
    expect(threadsOfReview(threads, 6).map((t) => t.id)).toEqual([b.id]);
  });

  test('pending comments without line/side are placed from the diff hunk (GET reviews/{id}/comments)', () => {
    const p = c({ line: undefined, side: undefined, position: 2, pull_request_review_id: 9, diff_hunk: '@@ -0,0 +1,3 @@\n+a\n+b' });
    const [t] = buildThreads([], [p], 9);
    expect(t).toMatchObject({ line: 2, side: 'RIGHT', isOutdated: false, hasPending: true });
    expect(threadsByLine([t!]).get(lineKey('a.ts', 'RIGHT', 2))?.[0]?.id).toBe(p.id);
    expect(anchorFromHunk('@@ -3,2 +3,1 @@\n c\n-d')).toEqual({ line: 4, side: 'LEFT' });
    expect(anchorFromHunk('')).toBeNull();
  });

  test('multi-line threads: row count and the diff hunk preview', () => {
    const [t] = buildThreads([c({ start_line: 2, line: 3 })]);
    expect(threadRowCount(t!)).toBe(2);
    expect(hunkPreview(t!.diffHunk, threadRowCount(t!)).map((l) => [l.type, l.right])).toEqual([
      ['ADDITION', 2],
      ['CONTEXT', 3],
    ]);
  });
});

describe('conversationReviews', () => {
  const review = (over: Partial<Review>): Review => ({ id: 1, node_id: '', user: { login: 'bart', id: 2 }, body: '', state: 'COMMENTED', html_url: '', pull_request_url: '', author_association: 'OWNER', commit_id: 'x', ...over }) as Review;
  test('a review without submitted_at takes its first comment time', () => {
    const threads = buildThreads([c({ pull_request_review_id: 7 })], [], null);
    const [r] = conversationReviews([review({ id: 7 })], threads);
    expect(r?.submitted_at).toBe(threads[0]?.comments[0]?.created_at);
  });
  test('threads of unlisted reviews get a review of their own', () => {
    const threads = buildThreads([c({ pull_request_review_id: 99 }), c({ pull_request_review_id: null })], [], null);
    const out = conversationReviews([], threads);
    expect(out.map((r) => r.id)).toEqual([99, -(threads[1]?.id ?? 0)]);
    expect(threadsOfConversationReview(threads, out[1]!.id)).toEqual([threads[1]]);
    expect(out.every((r) => r.submitted_at)).toBe(true);
  });
});
