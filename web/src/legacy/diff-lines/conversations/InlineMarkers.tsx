/*
 * Legacy source: packages/diff-lines/components/conversations/InlineMarkers.tsx (and
 * StartConversation.tsx / StartThreadComment.tsx for the new-comment card it renders as children).
 * InlineMarkers.module.css is imported unchanged.
 * Kept: the markup under the code cell (`d-flex pt-1` pulled into the comment gutter,
 * `markersWrapper`, one `mt-1 border rounded-2 color-border-default color-shadow-small` card per
 * thread), event isolation from the diff row (clicks and mouse events stop at the markers), and
 * StartThreadComment's heading with the viewer avatar ("Add a comment on line R12").
 * Changed: the new-comment card has the default background (it sits on the selected rows); no
 * dialog (keyboard focus) mode, marker navigation, annotations or threads loaded
 * lazily; threads come from ReviewThreadsContext.
 */
import {XIcon} from '@primer/octicons-react'
import {Heading, IconButton} from '@primer/react'
import {clsx} from 'clsx'

import type {CommentTarget} from '../../../api/review-comments'
import type {ReviewThread} from '../../../views/pulls/review-threads'
import {GitVaultAvatar} from '../../gitvault-avatar/GitVaultAvatar'
import {AddCommentEditor} from './AddCommentEditor'
import {InlineReviewThread} from './InlineReviewThread'
import styles from './InlineMarkers.module.css'
import {useReviewThreadsContext} from './ReviewThreadsContext'

const stop = (e: React.SyntheticEvent) => e.stopPropagation()

export function InlineMarkers({threads, gutterSizeOffset, children}: {threads: ReviewThread[]; gutterSizeOffset: string; children?: React.ReactNode}) {
  return (
    // eslint-disable-next-line jsx-a11y/no-static-element-interactions -- legacy event isolation
    <div
      className="d-flex pt-1"
      style={{marginRight: `-${gutterSizeOffset}`}}
      onClick={stop}
      onKeyDown={stop}
      onKeyUp={stop}
      onMouseDown={stop}
      onMouseUp={stop}
      data-inline-markers
    >
      <div className={styles.markersWrapper}>
        {threads.map((thread, i) => (
          <div
            key={`review-thread-${thread.id}`}
            className={clsx('mt-1 border rounded-2 color-border-default color-shadow-small', i === threads.length - 1 && !children ? 'mb-1' : 'mb-2')}
            data-first-marker={i === 0}
            data-marker-id={`${thread.id}`}
          >
            <InlineReviewThread thread={thread} isFirstThread={i === 0} />
          </div>
        ))}
        {children}
      </div>
    </div>
  )
}

/** Legacy StartConversation → StartThreadComment: the new-thread card under the selected row(s). */
export function StartConversation({target, title, onClose}: {target: CommentTarget; title: string; onClose: () => void}) {
  const ctx = useReviewThreadsContext()
  if (!ctx?.viewer) return null
  return (
    <div className="border rounded-2 color-border-default bgColor-default mt-2 mb-1">
      <div className="px-2 pb-2 pt-1">
        <div className="d-flex flex-justify-between flex-items-center">
          <Heading as="h4" className="f5 ml-1 pt-1 pb-2 d-flex">
            <GitVaultAvatar alt={ctx.viewer.login} size={24} src={ctx.viewer.avatarUrl} className="mr-2" />
            <span>{`Add a comment on ${title}`}</span>
          </Heading>
          <IconButton variant="invisible" icon={XIcon} onClick={onClose} aria-label="Cancel" />
        </div>
        <AddCommentEditor
          focusOnMount
          commentBatchPending={ctx.hasPendingReview}
          onCancelComment={onClose}
          onAddComment={(body, mode) => ctx.addThread(target, body, mode)}
          userHref={ctx.userHref}
          issueHref={ctx.issueHref}
        />
      </div>
    </div>
  )
}
