// Legacy source: packages/timeline-items/components/row/Ago.tsx (unchanged).
import {Link} from '@primer/react'

import {IssueRelativeTime} from '../../ago/Ago'
import styles from './row.module.css'

type AgoProps = {
  timestamp: Date
  linkUrl?: string
}

export function Ago({timestamp, linkUrl}: AgoProps): React.ReactElement {
  return (
    <Link href={linkUrl} className={styles.timelineAgoLink}>
      <IssueRelativeTime datetime={timestamp.toISOString()} />
    </Link>
  )
}
