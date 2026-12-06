/**
 * New (no legacy source): groups REST review comments into the review threads the legacy diff and
 * conversation components render. In the legacy app the server sent threads ready-made (GraphQL
 * `PullRequestReviewThread`: `isResolved`, `isOutdated`, `resolvedBy`, `line`, `startLine`,
 * `diffSide`, comments). Over REST a thread is a root comment plus every comment whose
 * `in_reply_to_id` chain leads to it.
 */
import type { Review } from '../../api/pulls';
import type { DiffSide, ReviewComment } from '../../api/review-comments';
import { parsePatch } from '../../legacy/diff-lines/parse-patch';
import type { DiffLine } from '../../legacy/diff-lines/types';

export interface ReviewThread {
  /** The root comment id. */
  id: number;
  path: string;
  /** End line in the current diff, or the original line when outdated. */
  line: number | null;
  startLine: number | null;
  side: DiffSide;
  startSide: DiffSide;
  isOutdated: boolean;
  isResolved: boolean;
  resolvedBy: string | null;
  /** True when any comment still belongs to the viewer's pending review. */
  hasPending: boolean;
  diffHunk: string;
  comments: ThreadComment[];
}

export interface ThreadComment extends ReviewComment {
  isPending: boolean;
}

const time = (c: ReviewComment) => Date.parse(c.created_at) || 0;

/**
 * Build threads from the submitted comments and the comments of the viewer's pending review
 * (`pendingReviewId`). Comments are sorted oldest first; threads by their root comment.
 */
export function buildThreads(submitted: ReviewComment[], pending: ReviewComment[] = [], pendingReviewId: number | null = null): ReviewThread[] {
  const byId = new Map<number, ThreadComment>();
  for (const c of submitted) byId.set(c.id, { ...c, isPending: false });
  for (const c of pending) byId.set(c.id, { ...c, isPending: pendingReviewId !== null && c.pull_request_review_id === pendingReviewId });

  const rootOf = (c: ThreadComment): ThreadComment => {
    let cur = c;
    const seen = new Set<number>();
    while (cur.in_reply_to_id && byId.has(cur.in_reply_to_id) && !seen.has(cur.id)) {
      seen.add(cur.id);
      cur = byId.get(cur.in_reply_to_id) as ThreadComment;
    }
    return cur;
  };

  const groups = new Map<number, ThreadComment[]>();
  for (const c of byId.values()) {
    const root = rootOf(c);
    const list = groups.get(root.id) ?? [];
    list.push(c);
    groups.set(root.id, list);
  }

  const threads: ReviewThread[] = [];
  for (const [id, list] of groups) {
    list.sort((a, b) => time(a) - time(b) || a.id - b.id);
    const root = byId.get(id) as ThreadComment;
    const isOutdated = root.position === null && (root.line === null || root.line === undefined);
    // `GET …/reviews/{id}/comments` (pending comments) has no `line`/`side`, only `position` and the
    // `diff_hunk`, whose last row is the commented line.
    const anchor = !isOutdated && (root.line === null || root.line === undefined) ? anchorFromHunk(root.diff_hunk) : null;
    const line = (isOutdated ? root.original_line : (root.line ?? anchor?.line)) ?? null;
    const startLine = (isOutdated ? root.original_start_line : root.start_line) ?? null;
    const resolvedComment = list.find((c) => c.resolved);
    threads.push({
      id,
      path: root.path,
      line,
      startLine: startLine !== null && startLine !== line ? startLine : null,
      side: root.side ?? anchor?.side ?? 'RIGHT',
      startSide: root.start_side ?? root.side ?? anchor?.side ?? 'RIGHT',
      isOutdated,
      isResolved: !!resolvedComment,
      resolvedBy: resolvedComment?.resolved_by?.login ?? null,
      hasPending: list.some((c) => c.isPending),
      diffHunk: root.diff_hunk,
      comments: list,
    });
  }
  return threads.sort((a, b) => time(a.comments[0] as ThreadComment) - time(b.comments[0] as ThreadComment) || a.id - b.id);
}

/** The commented line of a REST `diff_hunk`: its last row (a deletion is on the LEFT side). */
export function anchorFromHunk(diffHunk: string | null | undefined): { line: number; side: DiffSide } | null {
  if (!diffHunk) return null;
  const last = parsePatch(diffHunk).filter((l) => l.type !== 'HUNK').at(-1);
  if (!last) return null;
  if (last.type === 'DELETION') return last.left === null ? null : { line: last.left, side: 'LEFT' };
  return last.right === null ? null : { line: last.right, side: 'RIGHT' };
}

/** Key of the diff row a thread is drawn under: path, side and end line. */
export const lineKey = (path: string, side: DiffSide, line: number) => `${path}\u0000${side}\u0000${line}`;

/** Current (not outdated) threads by the row they belong to. */
export function threadsByLine(threads: ReviewThread[]): Map<string, ReviewThread[]> {
  const out = new Map<string, ReviewThread[]>();
  for (const t of threads) {
    if (t.isOutdated || t.line === null) continue;
    const k = lineKey(t.path, t.side, t.line);
    out.set(k, [...(out.get(k) ?? []), t]);
  }
  return out;
}

/** Threads that start with a comment of review `reviewId` (legacy `assignThreadsToReviews`). */
export function threadsOfReview(threads: ReviewThread[], reviewId: number): ReviewThread[] {
  return threads.filter((t) => t.comments[0]?.pull_request_review_id === reviewId);
}

/** The pending comments of the viewer, oldest first (legacy `useGetPendingCommentsFromStore`). */
export function pendingComments(threads: ReviewThread[]): Array<{ thread: ReviewThread; comment: ThreadComment }> {
  return threads.flatMap((thread) => thread.comments.filter((c) => c.isPending).map((comment) => ({ thread, comment })));
}

/**
 * Rows of a REST `diff_hunk` for a static preview: the last `count` rows, which end at the commented
 * line (legacy ThreadPreview shows the commented line, or the whole range of a multi-line thread).
 */
export function hunkPreview(diffHunk: string, count: number): DiffLine[] {
  const rows = parsePatch(diffHunk).filter((l) => l.type !== 'HUNK');
  return rows.slice(Math.max(rows.length - Math.max(count, 1), 0));
}

/** Number of rows a thread covers: 1, or the size of its line range on one side. */
export const threadRowCount = (t: ReviewThread) => (t.startLine !== null && t.line !== null ? Math.abs(t.line - t.startLine) + 1 : 1);

/**
 * The reviews the Conversation shows, with every submitted review thread reachable (legacy shows
 * each thread under its review in the timeline, whatever the timeline endpoint returns): a review
 * without `submitted_at` takes the time of its first comment, and threads whose review is not
 * listed (or have no review id) get a comment-only review of their own.
 */
export function conversationReviews(reviews: Review[], threads: ReviewThread[]): Review[] {
  const firstAt = (id: number) =>
    threads
      .filter((t) => t.comments[0]?.pull_request_review_id === id)
      .map((t) => t.comments[0]?.created_at ?? '')
      .filter(Boolean)
      .sort()[0];
  const out: Review[] = reviews.map((r) => (r.submitted_at || r.state === 'PENDING' ? r : { ...r, submitted_at: firstAt(r.id) }));
  const known = new Set(reviews.map((r) => r.id));
  for (const t of threads) {
    const root = t.comments[0];
    if (!root || t.hasPending && t.comments.every((c) => c.isPending)) continue;
    const id = root.pull_request_review_id ?? -t.id;
    if (known.has(id)) continue;
    known.add(id);
    out.push({
      id,
      node_id: '',
      user: root.user,
      body: '',
      state: 'COMMENTED',
      html_url: root.html_url,
      pull_request_url: '',
      author_association: root.author_association,
      submitted_at: root.created_at,
      commit_id: root.commit_id,
    });
  }
  return out;
}

/** Threads of a review in the Conversation, including the ones grouped by `conversationReviews`. */
export function threadsOfConversationReview(threads: ReviewThread[], reviewId: number): ReviewThread[] {
  return reviewId < 0 ? threads.filter((t) => t.id === -reviewId) : threadsOfReview(threads, reviewId);
}
