/*
 * Replaces the legacy diff store and relay mutations the conversation components read from
 * (packages/diff-lines/contexts/DiffContext, stores/DiffStore, use-resolve-thread-mutation,
 * use-add-comment-mutation, ...): one React context with the review threads of the pull request,
 * the viewer, and the write actions. The value is built by `useReviewThreads`
 * (src/views/pulls/use-review-threads.ts) from the REST review comment endpoints.
 * Without a provider the diff renders without comments (the compare view).
 */
import { createContext, use } from 'react';

import type { CommentTarget } from '../../../api/review-comments';
import type { ReviewThread } from '../../../views/pulls/review-threads';

export type CommentMode = 'single' | 'review';

export interface ReviewViewer {
  login: string;
  avatarUrl: string;
  profileHref?: string;
}

export interface ReviewThreadsValue {
  viewer: ReviewViewer | null;
  pullAuthorLogin?: string;
  repository: { isPrivate: boolean; name: string; owner: { login: string } };
  pullUrl: string;
  /** Legacy `commentBatchPending`: the viewer has a pending review. */
  hasPendingReview: boolean;
  /** Current threads drawn under the row `path` / `side` / `line`. */
  threadsAt: (path: string, side: 'LEFT' | 'RIGHT', line: number) => ReviewThread[];
  userHref: (login: string) => string;
  issueHref?: (n: number) => string;
  addThread: (target: CommentTarget, body: string, mode: CommentMode) => Promise<void>;
  reply: (thread: ReviewThread, body: string, mode: CommentMode) => Promise<void>;
  edit: (commentId: number, body: string) => Promise<void>;
  remove: (commentId: number) => Promise<void>;
  setResolved: (thread: ReviewThread, resolved: boolean) => Promise<void>;
}

export const ReviewThreadsContext = createContext<ReviewThreadsValue | null>(null);

export const useReviewThreadsContext = () => use(ReviewThreadsContext);
