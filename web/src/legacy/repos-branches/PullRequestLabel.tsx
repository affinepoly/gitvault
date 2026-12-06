// Ported from legacy packages/repos-branches/components/PullRequestLabel.tsx. Stub: our API has no
// pull requests, so the table never renders it (pull request config is disabled). Kept for when
// the backend provides branch pull requests. Changed: hovercard attributes dropped, Primer `Link`
// -> plain anchor with our muted-link class (src/styles/legacy.module.css), repo prop dropped (only fed the hovercard).
import type {PullRequestStatus, PullRequest} from './types'
import PullRequestMetadataLabel from './PullRequestMetadataLabel'

import styles from './PullRequestLabel.module.css'
import legacy from '../../styles/legacy.module.css'

interface PullRequestLabelProps {
  pullRequest: PullRequest
}

function getStatus(pullRequest: PullRequest): PullRequestStatus {
  if (pullRequest.state === 'open' && pullRequest.reviewableState === 'draft') {
    return 'DRAFT'
  } else if (pullRequest.state === 'open') {
    return 'OPEN'
  } else if (pullRequest.merged) {
    return 'MERGED'
  } else {
    return 'CLOSED'
  }
}

function formatStatus(status: PullRequestStatus): string {
  if (!status) return ''
  return status[0] + status.slice(1).toLowerCase()
}

export default function PullRequestLabel({pullRequest}: PullRequestLabelProps) {
  const {permalink, number} = pullRequest
  const status = getStatus(pullRequest)
  return (
    <a
      href={permalink}
      target="_blank"
      rel="noreferrer"
      aria-label={`${formatStatus(status)} pull request #${number}`}
      className={`${legacy.linkMuted} ${styles.PullRequestLink}`}
    >
      <PullRequestMetadataLabel kind="pull-request" number={pullRequest.number} status={status} />
    </a>
  )
}
