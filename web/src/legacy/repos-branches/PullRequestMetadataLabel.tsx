// Imported from legacy packages/repos-branches/components/PullRequestMetadataLabel.tsx (only the
// `../types` import path changed). Used by the PullRequestLabel stub; no pull request data yet.
import {
  GitMergeIcon,
  GitMergeQueueIcon,
  GitPullRequestClosedIcon,
  GitPullRequestDraftIcon,
  GitPullRequestIcon,
} from '@primer/octicons-react'
import {Label} from '@primer/react'

import type {PullRequestStatus} from './types'

import styles from './PullRequestMetadataLabel.module.css'

interface BaseProps {
  kind: 'merge-queue' | 'pull-request'
}
interface MergeQueueLabelProps extends BaseProps {
  kind: 'merge-queue'
  queueCount: number // Number of pull requests in the queue
}

interface PullRequestLabelProps extends BaseProps {
  kind: 'pull-request'
  number: number // Pull request number
  status: PullRequestStatus // Pull request status
}

type PullRequestMetadata = MergeQueueLabelProps | PullRequestLabelProps
function LabelIcon({
  kind,
  status,
  queueCount,
}: {
  kind: 'pull-request' | 'merge-queue'
  status: PullRequestStatus | null
  queueCount: number | null
}): React.ReactElement {
  if (kind === 'pull-request') {
    switch (status) {
      case 'OPEN':
        return (
          <div data-testid="open-pull-request-icon">
            <GitPullRequestIcon size={14} className="fgColor-open" />
          </div>
        )
      case 'CLOSED':
        return (
          <div data-testid="closed-pull-request-icon">
            <GitPullRequestClosedIcon size={14} className="fgColor-closed" />
          </div>
        )
      case 'MERGED':
        return (
          <div data-testid="merged-pull-request-icon">
            <GitMergeIcon size={14} className="fgColor-done" />
          </div>
        )
      case 'DRAFT':
      default:
        return (
          <div data-testid="draft-pull-request-icon">
            <GitPullRequestDraftIcon size={14} className="fgColor-draft" />
          </div>
        )
    }
  }
  if ((queueCount || 0) > 0) {
    return (
      <div data-testid="merge-queue-icon">
        <GitMergeQueueIcon size={14} className="fgColor-attention" />
      </div>
    )
  }
  return (
    <div data-testid="merge-queue-icon">
      <GitMergeQueueIcon size={14} className="fgColor-muted" />
    </div>
  )
}

export default function PullRequestMetadataLabel(pullRequestMetadata: PullRequestMetadata) {
  const number =
    pullRequestMetadata.kind === 'pull-request' ? pullRequestMetadata.number : pullRequestMetadata.queueCount
  return (
    <Label size="small" className={styles.StatusLabel}>
      <LabelIcon
        kind={pullRequestMetadata.kind}
        status={pullRequestMetadata.kind === 'pull-request' ? pullRequestMetadata.status : null}
        queueCount={pullRequestMetadata.kind === 'merge-queue' ? number : null}
      />
      <span className={styles.LabelText}>
        {pullRequestMetadata.kind === 'pull-request' ? '#' : ''}
        {number}
      </span>
    </Label>
  )
}
