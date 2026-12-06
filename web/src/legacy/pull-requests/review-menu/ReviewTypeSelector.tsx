/*
 * Legacy source: packages/pull-requests/components/review-menu/ReviewTypeSelector.tsx.
 * ReviewTypeSelector.module.css is imported unchanged.
 * Kept: the RadioGroup with Comment / Approve / Request changes, their sub-labels and the
 * disabled reasons; hidden when the pull request cannot be reviewed.
 * Changed: no ScopedCommands (Mod+Enter is handled by the comment box), no Copilot attribution,
 * push-policy or stacked-branch sub-labels (GitVault has none of these).
 */
import {FormControl, Radio, RadioGroup} from '@primer/react'
import type {ReactNode} from 'react'

import type {PullRequestStateType} from '../../../views/pulls/pull-state'
import {isReviewablePullRequestState, REVIEW_EVENT_LABELS, ReviewEvent, type AllowedNonCommentReviewType, type ReviewEventType} from './review-mode'
import styles from './ReviewTypeSelector.module.css'

export function ReviewTypeSelector({
  pullRequestState,
  reviewEvent,
  viewerAllowedNonCommentReviewTypes,
  viewerCanWriteToRepo,
  viewerIsAuthor,
  handleReviewEventChange,
}: {
  pullRequestState: PullRequestStateType
  reviewEvent: ReviewEventType
  viewerAllowedNonCommentReviewTypes: AllowedNonCommentReviewType[]
  viewerCanWriteToRepo: boolean
  viewerIsAuthor: boolean
  handleReviewEventChange: (newReviewEvent: string | null) => void
}) {
  if (!isReviewablePullRequestState(pullRequestState)) return null

  const approveDisabled = !viewerAllowedNonCommentReviewTypes.includes('APPROVE')
  const requestChangesDisabled = !viewerAllowedNonCommentReviewTypes.includes('REQUEST_CHANGES')

  return (
    <RadioGroup name="reviewEvent" onChange={handleReviewEventChange} className={styles.RadioGroup}>
      <RadioGroup.Label visuallyHidden>Review event</RadioGroup.Label>
      <RadioButton
        checked={reviewEvent === ReviewEvent.comment}
        label={REVIEW_EVENT_LABELS.COMMENT}
        subLabel="Submit general feedback without explicit approval."
        value={ReviewEvent.comment}
      />
      <RadioButton
        checked={reviewEvent === ReviewEvent.approve}
        disabled={approveDisabled}
        label={REVIEW_EVENT_LABELS.APPROVE}
        subLabel={approveDisabled ? getApproveDisabledReason(viewerIsAuthor) : 'Submit feedback and approve merging these changes.'}
        value={ReviewEvent.approve}
      />
      <RadioButton
        checked={reviewEvent === ReviewEvent.requestChanges}
        disabled={requestChangesDisabled}
        label={REVIEW_EVENT_LABELS.REQUEST_CHANGES}
        value={ReviewEvent.requestChanges}
        subLabel={requestChangesDisabled ? getRequestChangesDisabledReason(viewerIsAuthor) : getRequestChangesSubLabel(viewerCanWriteToRepo)}
      />
    </RadioGroup>
  )
}

function RadioButton({checked, disabled, label, subLabel, value}: {checked?: boolean; disabled?: boolean; label: string; subLabel: ReactNode; value: string}) {
  return (
    <FormControl disabled={disabled}>
      <Radio checked={checked} value={value} className={styles.Radio} />
      <FormControl.Label className="d-flex flex-column">
        <span className="text-bold">{label}</span>
        <span className={styles.RadioText}>{subLabel}</span>
      </FormControl.Label>
    </FormControl>
  )
}

function getApproveDisabledReason(reviewerIsAuthor: boolean) {
  if (reviewerIsAuthor) return "Pull request authors can't approve their own pull requests."
  return 'Only users with explicit access to this repository may approve pull requests'
}

function getRequestChangesDisabledReason(reviewerIsAuthor: boolean) {
  if (reviewerIsAuthor) return "Pull request authors can't request changes on their own pull requests."
  return 'Only users with explicit access to this repository may request changes on pull requests'
}

function getRequestChangesSubLabel(viewerCanWriteToRepo: boolean) {
  if (!viewerCanWriteToRepo) return 'Submit feedback suggesting changes.'
  return 'Submit feedback that must be addressed before merging.'
}
