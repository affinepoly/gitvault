import { describe, expect, test } from 'vitest';

import { allowedNonCommentReviewTypes, effectiveReviewEvent, getAllowedReviewMode, isSubmitDisabled, menuTitle, submitLabel } from './review-mode';

describe('review mode', () => {
  test('reviewers of an open or draft pull request review; closed and merged ones take comments', () => {
    const types = allowedNonCommentReviewTypes({ viewerIsAuthor: false, signedIn: true });
    expect(types).toEqual(['APPROVE', 'REQUEST_CHANGES']);
    expect(getAllowedReviewMode({ viewerIsAuthor: false, viewerAllowedNonCommentReviewTypes: types, pullRequestState: 'OPEN' })).toBe('review');
    expect(getAllowedReviewMode({ viewerIsAuthor: false, viewerAllowedNonCommentReviewTypes: types, pullRequestState: 'DRAFT' })).toBe('review');
    expect(getAllowedReviewMode({ viewerIsAuthor: false, viewerAllowedNonCommentReviewTypes: types, pullRequestState: 'MERGED' })).toBe('comments');
    expect(getAllowedReviewMode({ viewerIsAuthor: false, viewerAllowedNonCommentReviewTypes: types, pullRequestState: 'CLOSED' })).toBe('comments');
  });

  test('authors keep the review mode but cannot approve or request changes', () => {
    const types = allowedNonCommentReviewTypes({ viewerIsAuthor: true, signedIn: true });
    expect(types).toEqual([]);
    expect(getAllowedReviewMode({ viewerIsAuthor: true, viewerAllowedNonCommentReviewTypes: types, pullRequestState: 'OPEN' })).toBe('review');
  });

  test('comments mode always submits COMMENT', () => {
    expect(effectiveReviewEvent('comments', 'APPROVE')).toBe('COMMENT');
    expect(effectiveReviewEvent('review', 'APPROVE')).toBe('APPROVE');
    expect(submitLabel('review')).toBe('Submit review');
    expect(menuTitle('comments')).toBe('Finish your comments');
  });

  test('a COMMENT review needs a body or pending comments; approvals do not', () => {
    expect(isSubmitDisabled({ submitting: false, hasReviewBody: false, event: 'COMMENT', pendingCount: 0 })).toBe(true);
    expect(isSubmitDisabled({ submitting: false, hasReviewBody: false, event: 'COMMENT', pendingCount: 2 })).toBe(false);
    expect(isSubmitDisabled({ submitting: false, hasReviewBody: true, event: 'COMMENT', pendingCount: 0 })).toBe(false);
    expect(isSubmitDisabled({ submitting: false, hasReviewBody: false, event: 'APPROVE', pendingCount: 0 })).toBe(false);
    expect(isSubmitDisabled({ submitting: true, hasReviewBody: true, event: 'APPROVE', pendingCount: 0 })).toBe(true);
  });
});
