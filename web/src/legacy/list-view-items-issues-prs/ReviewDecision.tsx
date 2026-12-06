// Legacy sources: packages/list-view-items-issues-prs/components/ReviewDecision.tsx and CheckRunStatus.tsx.
// Changed: take plain values instead of the `PullRequestRowSecondary` / `CheckRunStatusFromPullRequest` fragments.
import {CheckCircleFillIcon, NoEntryFillIcon, XCircleFillIcon} from '@primer/octicons-react'

import {ChecksStatusBadge} from '../commit-checks-status/ChecksStatusBadge'
import type {VariantType} from '../list-view/ListView/VariantContext'
import checkStyles from './CheckRunStatus.module.css'
import styles from './ReviewDecision.module.css'
import type {CheckRollup, ReviewDecisionValue} from './types'

export function ReviewDecision({decision, variant = 'default'}: {decision?: ReviewDecisionValue | null; variant?: VariantType}) {
  const reviewDecision = decision ? getStyledDecision(decision) : null
  if (!reviewDecision) return null

  return variant === 'default' ? (
    <div className={styles.reviewDecisionContainer}>
      {' '}
      &middot;
      <span className={styles.reviewDecisionContent}>{reviewDecision}</span>
    </div>
  ) : (
    <div className={styles.reviewDecisionContainer}>
      <span>&middot;</span>
      {reviewDecision}
    </div>
  )
}

function getStyledDecision(decision: string) {
  switch (decision) {
    case 'APPROVED':
      return (
        <>
          <CheckCircleFillIcon size={12} className={styles.approvedIcon} />{' '}
          <span className={styles.statusText}>Approved</span>
        </>
      )
    case 'CHANGES_REQUESTED':
      return (
        <>
          <XCircleFillIcon size={12} className={styles.changesRequestedIcon} />{' '}
          <span className={styles.statusText}>Changes requested</span>
        </>
      )
    case 'REVIEW_REQUIRED':
      return (
        <>
          <NoEntryFillIcon size={12} className={styles.reviewRequiredIcon} />{' '}
          <span className={styles.statusText}>Review required</span>
        </>
      )
    default:
      return null
  }
}

export function CheckRunStatus({checks, variant}: {checks?: CheckRollup | null; variant?: VariantType}) {
  if (!checks) return null
  const checkRunText = `${checks.successCount}/${checks.totalCount}`
  return (
    <span className={checkStyles.checkRunStatusContainer}>
      {' '}
      · <ChecksStatusBadge disablePopover statusRollup={checks.state.toLowerCase()} />
      <span>{variant === 'default' && checkRunText}</span>
    </span>
  )
}
