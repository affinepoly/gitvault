/**
 * Review threads of a pull request and the viewer's pending review, as the value of
 * ReviewThreadsContext (src/legacy/diff-lines/conversations/ReviewThreadsContext.tsx) plus what
 * the review menu needs (pending comments, submit, discard).
 *
 * Reads: `GET …/pulls/{n}/comments` (submitted) and, when `reviews` holds a PENDING review (the
 * API lists only the viewer's own), `GET …/pulls/{n}/reviews/{id}/comments`. Writes: see
 * src/api/review-comments.ts. After every write the comments are read again and `onReviewsChanged`
 * reloads the reviews (a single comment creates a COMMENTED review; a pending review appears or
 * disappears).
 */
import { useCallback, useEffect, useMemo, useState } from 'react';

import type { Client } from '../../api/client';
import type { Review } from '../../api/pulls';
import {
  addPendingComment,
  createPendingReview,
  createReviewComment,
  deletePendingReview,
  deleteReviewComment,
  listCommentsForReview,
  listReviewComments,
  replyToReviewComment,
  setThreadResolved,
  submitPendingReview,
  updateReviewComment,
  type ReviewComment,
  type ReviewEvent,
} from '../../api/review-comments';
import { createReview } from '../../api/pulls';
import type { ReviewThreadsValue, ReviewViewer } from '../../legacy/diff-lines/conversations/ReviewThreadsContext';
import { buildThreads, lineKey, pendingComments, threadsByLine, type ReviewThread } from './review-threads';

export interface UseReviewThreadsArgs {
  api: Client;
  owner: string;
  repo: string;
  number: number;
  headSha: string;
  pullAuthorLogin?: string;
  reviews: Review[];
  viewer: ReviewViewer | null;
  repository: ReviewThreadsValue['repository'];
  pullUrl: string;
  userHref: (login: string) => string;
  issueHref?: (n: number) => string;
  onReviewsChanged: () => Promise<void>;
}

export interface UseReviewThreads {
  context: ReviewThreadsValue;
  threads: ReviewThread[];
  pendingReview: Review | null;
  pending: ReturnType<typeof pendingComments>;
  /** The comments endpoint answered 404 (not mounted on this server yet). */
  unavailable: boolean;
  submitReview: (event: ReviewEvent, body: string) => Promise<Review>;
  discardReview: () => Promise<void>;
}

export function useReviewThreads(a: UseReviewThreadsArgs): UseReviewThreads {
  const { api, owner, repo, number, headSha, reviews, onReviewsChanged } = a;
  const [submitted, setSubmitted] = useState<ReviewComment[]>([]);
  const [pendingRows, setPendingRows] = useState<ReviewComment[]>([]);
  const [unavailable, setUnavailable] = useState(false);
  const pendingReview = useMemo(() => reviews.find((r) => r.state === 'PENDING') ?? null, [reviews]);
  const pendingId = pendingReview?.id ?? null;

  const load = useCallback(async () => {
    try {
      setSubmitted(await listReviewComments(api, owner, repo, number));
      setUnavailable(false);
    } catch (e) {
      setSubmitted([]);
      setUnavailable((e as { status?: number }).status === 404);
    }
    setPendingRows(pendingId === null ? [] : await listCommentsForReview(api, owner, repo, number, pendingId).catch(() => []));
  }, [api, owner, repo, number, pendingId]);

  useEffect(() => {
    void load();
  }, [load]);

  const threads = useMemo(
    () => buildThreads(submitted, pendingRows.filter((c) => !submitted.some((s) => s.id === c.id)), pendingId),
    [submitted, pendingRows, pendingId],
  );
  const byLine = useMemo(() => threadsByLine(threads), [threads]);
  const pending = useMemo(() => pendingComments(threads), [threads]);

  const after = useCallback(
    async (reviewsChanged: boolean) => {
      if (reviewsChanged) await onReviewsChanged();
      await load();
    },
    [load, onReviewsChanged],
  );

  /** The pending review id, starting an empty one first when there is none. */
  const ensurePending = useCallback(async () => pendingId ?? (await createPendingReview(api, owner, repo, number, headSha)).id, [api, owner, repo, number, headSha, pendingId]);

  const context: ReviewThreadsValue = useMemo(
    () => ({
      viewer: a.viewer,
      pullAuthorLogin: a.pullAuthorLogin,
      repository: a.repository,
      pullUrl: a.pullUrl,
      hasPendingReview: pendingId !== null,
      threadsAt: (path, side, line) => byLine.get(lineKey(path, side, line)) ?? [],
      userHref: a.userHref,
      issueHref: a.issueHref,
      addThread: async (target, body, mode) => {
        if (mode === 'single') {
          await createReviewComment(api, owner, repo, number, headSha, target, body);
          await after(true);
        } else if (pendingId === null) {
          await createPendingReview(api, owner, repo, number, headSha, { target, body });
          await after(true);
        } else {
          await addPendingComment(api, owner, repo, number, pendingId, headSha, body, { target });
          await after(false);
        }
      },
      reply: async (thread, body, mode) => {
        if (mode === 'single') {
          await replyToReviewComment(api, owner, repo, number, thread.id, body);
          await after(true);
        } else {
          const started = pendingId === null;
          const id = await ensurePending();
          await addPendingComment(api, owner, repo, number, id, headSha, body, { inReplyTo: thread.id });
          await after(started);
        }
      },
      edit: async (id, body) => {
        await updateReviewComment(api, owner, repo, id, body);
        await after(false);
      },
      remove: async (id) => {
        await deleteReviewComment(api, owner, repo, id);
        await after(false);
      },
      setResolved: async (thread, resolved) => {
        await setThreadResolved(api, owner, repo, thread.id, resolved);
        await after(false);
      },
    }),
    [a.viewer, a.pullAuthorLogin, a.repository, a.pullUrl, a.userHref, a.issueHref, pendingId, byLine, api, owner, repo, number, headSha, after, ensurePending],
  );

  const submitReview = useCallback(
    async (event: ReviewEvent, body: string) => {
      const r = pendingId === null ? await createReview(api, owner, repo, number, { event, body, commit_id: headSha }) : await submitPendingReview(api, owner, repo, number, pendingId, event, body);
      await onReviewsChanged();
      return r;
    },
    [api, owner, repo, number, headSha, pendingId, onReviewsChanged],
  );

  const discardReview = useCallback(async () => {
    if (pendingId === null) return;
    await deletePendingReview(api, owner, repo, number, pendingId);
    await onReviewsChanged();
  }, [api, owner, repo, number, pendingId, onReviewsChanged]);

  return { context, threads, pendingReview, pending, unavailable, submitReview, discardReview };
}
