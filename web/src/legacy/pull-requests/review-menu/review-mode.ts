/*
 * Legacy sources: packages/pull-requests/components/review-menu/get-allowed-review-mode.ts,
 * is-reviewable-pull-request-state.ts, and the `submitDisabled` / `effectiveReviewEvent` rules of
 * ReviewMenu.tsx. Kept free of React for unit tests.
 * Changed: `viewerAllowedNonCommentReviewTypes` came from the server; here it is derived like the
 * legacy server did (authors cannot approve or request changes on their own pull request; anyone
 * signed in may otherwise review). `pull_request_review_after_merged` is off, so merged pull
 * requests take comments only, like closed ones.
 */
import type { PullRequestStateType } from '../../../views/pulls/pull-state';

export type ReviewMode = 'comments' | 'review';
export type AllowedNonCommentReviewType = 'APPROVE' | 'REQUEST_CHANGES';

/** Legacy `ReviewEvent` (mutations/use-submit-review-mutation.ts); the values are the REST events. */
export const ReviewEvent = { comment: 'COMMENT', approve: 'APPROVE', requestChanges: 'REQUEST_CHANGES' } as const;
export type ReviewEventType = (typeof ReviewEvent)[keyof typeof ReviewEvent];

export const REVIEW_EVENT_LABELS: Record<ReviewEventType, string> = { COMMENT: 'Comment', APPROVE: 'Approve', REQUEST_CHANGES: 'Request changes' };

/** Open states are OPEN and DRAFT (legacy also QUEUED; GitVault has no merge queue). */
export function isReviewablePullRequestState(state: PullRequestStateType): boolean {
  return state === 'OPEN' || state === 'DRAFT';
}

export function allowedNonCommentReviewTypes({ viewerIsAuthor, signedIn }: { viewerIsAuthor: boolean; signedIn: boolean }): AllowedNonCommentReviewType[] {
  return signedIn && !viewerIsAuthor ? ['APPROVE', 'REQUEST_CHANGES'] : [];
}

export function getAllowedReviewMode({
  viewerIsAuthor,
  viewerAllowedNonCommentReviewTypes,
  pullRequestState,
}: {
  viewerIsAuthor: boolean;
  viewerAllowedNonCommentReviewTypes: AllowedNonCommentReviewType[];
  pullRequestState: PullRequestStateType;
}): ReviewMode {
  if (!isReviewablePullRequestState(pullRequestState)) return 'comments';
  if (viewerIsAuthor) return 'review';
  if (viewerAllowedNonCommentReviewTypes.includes('APPROVE') || viewerAllowedNonCommentReviewTypes.includes('REQUEST_CHANGES')) return 'review';
  return 'comments';
}

/** Legacy `effectiveReviewEvent`: in comments mode the event is always COMMENT. */
export const effectiveReviewEvent = (mode: ReviewMode, event: ReviewEventType): ReviewEventType => (mode === 'comments' ? ReviewEvent.comment : event);

/**
 * Legacy `submitDisabled`: a COMMENT review needs a body or at least one pending comment; an
 * approval or a change request may be submitted without a body.
 */
export function isSubmitDisabled({
  submitting,
  hasReviewBody,
  event,
  pendingCount,
}: {
  submitting: boolean;
  hasReviewBody: boolean;
  event: ReviewEventType;
  pendingCount: number;
}): boolean {
  return submitting || (!hasReviewBody && event === ReviewEvent.comment && !pendingCount);
}

/** The label of the toolbar button and the menu title: "Submit review" / "Finish your comments". */
export const submitLabel = (mode: ReviewMode) => `Submit ${mode}`;
export const menuTitle = (mode: ReviewMode) => `Finish your ${mode}`;
