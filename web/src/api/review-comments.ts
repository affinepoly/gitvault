/**
 * Pull request review comments and the pending review flow.
 *
 * REST, as in the legacy API (app/api/pull_comments.rb, pull_request_reviews.rb):
 * - `GET  /repos/{o}/{r}/pulls/{n}/comments`: submitted review comments (pending ones are left out).
 * - `POST /repos/{o}/{r}/pulls/{n}/comments`: a single comment (`path`, `line`, `side`,
 *   `start_line`, `start_side`, `commit_id`) or a reply (`in_reply_to`); either one is submitted at once.
 * - `POST /repos/{o}/{r}/pulls/{n}/comments/{id}/replies`: reply to a thread.
 * - `PATCH`/`DELETE /repos/{o}/{r}/pulls/comments/{id}`: edit, delete.
 * - `POST /repos/{o}/{r}/pulls/{n}/reviews` without `event`: start a PENDING review (with its first comments).
 * - `GET  /repos/{o}/{r}/pulls/{n}/reviews/{id}/comments`: the comments of a review, pending ones included.
 * - `POST /repos/{o}/{r}/pulls/{n}/reviews/{id}/events`: submit the pending review.
 * - `DELETE /repos/{o}/{r}/pulls/{n}/reviews/{id}`: discard the pending review.
 *
 * Proposed (legacy did these over GraphQL; there is no REST equivalent):
 * - `POST /repos/{o}/{r}/pulls/{n}/comments` with `pull_request_review_id` adds the comment to the
 *   viewer's pending review instead of submitting it (GraphQL `addPullRequestReviewThread` /
 *   `addPullRequestReviewComment`).
 * - `PUT`/`DELETE /repos/{o}/{r}/pulls/comments/{id}/resolution` resolves / unresolves the thread the
 *   comment belongs to (GraphQL `resolveReviewThread` / `unresolveReviewThread`); comments then carry
 *   `resolved` and `resolved_by`.
 */
import type { Client } from './client';
import { qs, repoBase, send } from './http';
import type { AuthorAssociation, SimpleUser } from './issues';
import type { Review } from './pulls';

export type DiffSide = 'LEFT' | 'RIGHT';

export interface ReviewComment {
  id: number;
  node_id?: string;
  pull_request_review_id: number | null;
  in_reply_to_id?: number;
  user: SimpleUser | null;
  body: string;
  path: string;
  /** Row in the current diff (1 = first row after the first hunk header); `null` when outdated. */
  position: number | null;
  original_position?: number | null;
  line?: number | null;
  original_line?: number | null;
  start_line?: number | null;
  original_start_line?: number | null;
  side?: DiffSide | null;
  start_side?: DiffSide | null;
  subject_type?: 'line' | 'file';
  diff_hunk: string;
  commit_id: string;
  original_commit_id: string;
  created_at: string;
  updated_at: string;
  html_url: string;
  author_association: AuthorAssociation | string;
  /** Proposed: set on the comments of a resolved thread. */
  resolved?: boolean;
  resolved_by?: SimpleUser | null;
}

/** Where a new thread goes: the end line and side, plus the start of a multi-line range. */
export interface CommentTarget {
  path: string;
  line: number;
  side: DiffSide;
  start_line?: number;
  start_side?: DiffSide;
}

const pulls = (o: string, r: string) => `${repoBase(o, r)}/pulls`;

async function allPages<T>(c: Client, path: string): Promise<T[]> {
  const out: T[] = [];
  for (let page = 1; page <= 30; page++) {
    const rows = (await c.get<T[]>(`${path}${qs({ per_page: 100, page })}`)) ?? [];
    out.push(...rows);
    if (rows.length < 100) break;
  }
  return out;
}

export function listReviewComments(c: Client, o: string, r: string, n: number): Promise<ReviewComment[]> {
  return allPages<ReviewComment>(c, `${pulls(o, r)}/${n}/comments`);
}

export function listCommentsForReview(c: Client, o: string, r: string, n: number, reviewId: number): Promise<ReviewComment[]> {
  return allPages<ReviewComment>(c, `${pulls(o, r)}/${n}/reviews/${reviewId}/comments`);
}

const targetBody = (t: CommentTarget) => ({
  path: t.path,
  line: t.line,
  side: t.side,
  ...(t.start_line !== undefined && t.start_line !== t.line ? { start_line: t.start_line, start_side: t.start_side ?? t.side } : {}),
});

/** A single, submitted comment on a line or range. */
export function createReviewComment(c: Client, o: string, r: string, n: number, commitId: string, t: CommentTarget, body: string): Promise<ReviewComment> {
  return send<ReviewComment>(c, 'POST', `${pulls(o, r)}/${n}/comments`, { body, commit_id: commitId, ...targetBody(t) });
}

export function replyToReviewComment(c: Client, o: string, r: string, n: number, commentId: number, body: string): Promise<ReviewComment> {
  return send<ReviewComment>(c, 'POST', `${pulls(o, r)}/${n}/comments/${commentId}/replies`, { body });
}

/** Proposed: add a comment (or, with `inReplyTo`, a reply) to the viewer's pending review. */
export function addPendingComment(
  c: Client,
  o: string,
  r: string,
  n: number,
  reviewId: number,
  commitId: string,
  body: string,
  where: { target: CommentTarget } | { inReplyTo: number },
): Promise<ReviewComment> {
  return send<ReviewComment>(c, 'POST', `${pulls(o, r)}/${n}/comments`, {
    body,
    commit_id: commitId,
    pull_request_review_id: reviewId,
    ...('target' in where ? targetBody(where.target) : { in_reply_to: where.inReplyTo }),
  });
}

export function updateReviewComment(c: Client, o: string, r: string, id: number, body: string): Promise<ReviewComment> {
  return send<ReviewComment>(c, 'PATCH', `${pulls(o, r)}/comments/${id}`, { body });
}

export function deleteReviewComment(c: Client, o: string, r: string, id: number): Promise<void> {
  return send(c, 'DELETE', `${pulls(o, r)}/comments/${id}`);
}

/** Proposed: resolve or unresolve the thread of `commentId`. */
export function setThreadResolved(c: Client, o: string, r: string, commentId: number, resolved: boolean): Promise<unknown> {
  return send(c, resolved ? 'PUT' : 'DELETE', `${pulls(o, r)}/comments/${commentId}/resolution`);
}

/** Start the viewer's pending review (no `event`), optionally with its first comment. */
export function createPendingReview(c: Client, o: string, r: string, n: number, commitId: string, first?: { target: CommentTarget; body: string }): Promise<Review> {
  return send<Review>(c, 'POST', `${pulls(o, r)}/${n}/reviews`, {
    commit_id: commitId,
    ...(first ? { comments: [{ ...targetBody(first.target), body: first.body }] } : {}),
  });
}

export type ReviewEvent = 'COMMENT' | 'APPROVE' | 'REQUEST_CHANGES';

export function submitPendingReview(c: Client, o: string, r: string, n: number, reviewId: number, event: ReviewEvent, body: string): Promise<Review> {
  return send<Review>(c, 'POST', `${pulls(o, r)}/${n}/reviews/${reviewId}/events`, { event, body });
}

export function deletePendingReview(c: Client, o: string, r: string, n: number, reviewId: number): Promise<Review> {
  return send<Review>(c, 'DELETE', `${pulls(o, r)}/${n}/reviews/${reviewId}`);
}
