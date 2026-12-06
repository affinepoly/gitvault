// Legacy source: packages/timeline-items/components/row/TimelineRowBorder.tsx and TimelineDivider.tsx.
// Changed: the item key is passed in directly; `issue_inline_avatars` is off.
import {Spinner} from '@primer/react'
import {clsx} from 'clsx'

import dividerStyles from './TimelineDivider.module.css'
import styles from './TimelineRowBorder.module.css'

export type TimelineRowBorderCommentParams = {
  first: boolean
  last: boolean
  viewerDidAuthor?: boolean
}

export type TimelineRowBorderProps = {
  children: React.ReactNode
  addDivider: boolean
  itemKey: string
  isMajor?: boolean
  isHighlighted?: boolean
  className?: string
  commentParams?: TimelineRowBorderCommentParams
  ref?: React.Ref<HTMLDivElement>
}

export const TimelineRowBorder = ({ref, ...props}: TimelineRowBorderProps) => {
  const {children, addDivider, itemKey, isMajor, isHighlighted, commentParams, className} = props
  return (
    <div className={styles.Box}>
      {addDivider && <TimelineDivider id={itemKey} />}
      <div
        data-timeline-event-id={itemKey}
        data-highlighted-event={isHighlighted}
        ref={ref}
        className={clsx(
          styles.shared,
          isMajor && styles.major,
          isMajor && commentParams?.viewerDidAuthor && styles.viewerDidAuthor,
          !isMajor && styles.default,
          isHighlighted && styles.highlighted,
          className,
        )}
        data-testid={`timeline-row-border-${itemKey}`}
      >
        {children}
      </div>
    </div>
  )
}
TimelineRowBorder.displayName = 'TimelineRowBorder'

type TimelineDividerProps = {
  isLoading?: boolean
  isHovered?: boolean
  id?: string
}

export const TimelineDivider = ({isLoading, isHovered, id}: TimelineDividerProps) => (
  <div
    data-testid={id ? `timeline-divider-${id}` : undefined}
    className={clsx(dividerStyles.Box, isLoading && dividerStyles.loading)}
  >
    {isLoading ? (
      <Spinner size={'small'} />
    ) : (
      <>
        <div className={dividerStyles.Box_1} />
        <div className={clsx(dividerStyles.Box_2, isHovered && dividerStyles.hovered)} />
      </>
    )}
  </div>
)
