// Legacy sources: packages/mergebox/accessible-review-summary.ts (unchanged apart from the input
// type) and the ConsolidatedReviewState of components/sections/ReviewerSection.tsx, derived here
// from REST reviews and `mergeable_state` instead of the merge requirements.

export type MergeBoxReview = {login: string; state: string}

/** Legacy accessible-review-summary.ts. */
export function accessibleReviewSummary(reviews: MergeBoxReview[]): string {
  const changeRequests = reviews.filter((r) => r.state === 'CHANGES_REQUESTED').length
  const approvals = reviews.filter((r) => r.state === 'APPROVED').length
  if (changeRequests === 0 && approvals === 0) return 'No applicable reviews submitted'
  const changeRequestText = changeRequests > 0 ? `${changeRequests} change${changeRequests === 1 ? '' : 's'} requested` : undefined
  const approvalText = approvals > 0 ? `${approvals} approving review${approvals === 1 ? '' : 's'}` : undefined
  return [changeRequestText, approvalText].filter(Boolean).join(', ')
}

export type ConsolidatedReviewState = 'APPROVED' | 'CHANGES_REQUESTED' | 'REVIEW_REQUIRED' | 'REVIEWED' | 'REVIEW_REQUESTED'

export function consolidatedReviewState(reviews: MergeBoxReview[], pending: string[], blocked: boolean): ConsolidatedReviewState | null {
  if (reviews.some((r) => r.state === 'CHANGES_REQUESTED')) return 'CHANGES_REQUESTED'
  if (blocked && !reviews.some((r) => r.state === 'APPROVED')) return 'REVIEW_REQUIRED'
  if (reviews.some((r) => r.state === 'APPROVED')) return 'APPROVED'
  if (pending.length) return 'REVIEW_REQUESTED'
  return null
}
