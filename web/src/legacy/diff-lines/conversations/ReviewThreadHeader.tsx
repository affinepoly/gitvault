/*
 * Legacy source: packages/diff-lines/components/conversations/ReviewThreadHeader.tsx (with
 * ThreadBanner). Uses InlineReviewThread.module.css, imported unchanged.
 * Changed: reads the REST-built `ReviewThread`; no automated-review (Copilot) labels or
 * resolution reasons.
 */
import {ChevronDownIcon, ChevronRightIcon} from '@primer/octicons-react'
import {IconButton, Label} from '@primer/react'
import {clsx} from 'clsx'

import type {ReviewThread} from '../../../views/pulls/review-threads'
import styles from './InlineReviewThread.module.css'

interface ReviewThreadHeaderProps {
  thread: ReviewThread
  isCollapsed: boolean
  isFirstThread?: boolean
  onToggleCollapsed: () => void
  showLabels?: boolean
}

const letter = (side: 'LEFT' | 'RIGHT') => (side === 'LEFT' ? 'L' : 'R')

function ThreadBanner({thread}: {thread: ReviewThread}) {
  if (!thread.line) return <h2 className={styles.inlineReviewThreadHeading}>Comment on file</h2>
  if (!thread.startLine || thread.startLine === thread.line) {
    return (
      <h2 className={styles.inlineReviewThreadHeading}>
        Comment on line{' '}
        <span className="text-semibold fgColor-default">
          {letter(thread.side)}
          {thread.line}
        </span>
      </h2>
    )
  }
  return (
    <h2 className={styles.inlineReviewThreadHeading}>
      Comment on lines{' '}
      <span className="text-semibold fgColor-default">
        {letter(thread.startSide)}
        {thread.startLine}
      </span>{' '}
      to{' '}
      <span className="text-semibold fgColor-default">
        {letter(thread.side)}
        {thread.line}
      </span>
    </h2>
  )
}

export function ReviewThreadHeader({thread, isCollapsed, isFirstThread, onToggleCollapsed, showLabels = true}: ReviewThreadHeaderProps) {
  return (
    <div className={clsx('px-1', styles.ReviewThreadContainer)}>
      <IconButton
        aria-label={isCollapsed ? 'Expand comment' : 'Collapse comment'}
        icon={isCollapsed ? ChevronRightIcon : ChevronDownIcon}
        size="small"
        variant="invisible"
        onClick={onToggleCollapsed}
        data-is-first-collapse-button={isFirstThread}
      />
      <ThreadBanner thread={thread} />
      {showLabels && (
        <div className={styles.ResolvableContainer}>
          {thread.isOutdated && <Label variant="secondary">Outdated</Label>}
          {thread.isResolved && <Label variant="secondary">Resolved</Label>}
        </div>
      )}
    </div>
  )
}
