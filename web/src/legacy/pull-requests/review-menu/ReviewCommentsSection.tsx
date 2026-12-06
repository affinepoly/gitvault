/*
 * Legacy source: packages/pull-requests/components/review-menu/ReviewCommentsSection.tsx.
 * Kept: the open-by-default Details with the chevron, "Pending comments" heading and CounterLabel,
 * and one PendingCommentPreview per pending comment.
 * Changed: the pending comments are passed in (no store, Suspense or error boundary); the legacy
 * `tmp-mt-4` spacing class is the Primer `mt-4` utility.
 */
import {ChevronDownIcon, ChevronRightIcon} from '@primer/octicons-react'
import {CounterLabel, Details, Heading, useDetails} from '@primer/react'

import type {ReviewThread, ThreadComment} from '../../../views/pulls/review-threads'
import {PendingCommentPreview} from '../comments/PendingCommentPreview'

export function ReviewCommentsSection({
  commentsList,
  commentHref,
  handleNavigateToDiffComment,
}: {
  commentsList: Array<{thread: ReviewThread; comment: ThreadComment}>
  commentHref: (commentId: number) => string
  handleNavigateToDiffComment: () => void
}) {
  const {getDetailsProps, open} = useDetails({defaultOpen: true, closeOnOutsideClick: false})

  if (!commentsList.length) return null

  return (
    <Details {...getDetailsProps()}>
      <Details.Summary>
        <div className="d-flex flex-row flex-items-center gap-2 mt-4 mb-2">
          {open && <ChevronDownIcon className="fgColor-muted" />}
          {!open && <ChevronRightIcon className="fgColor-muted" />}
          <Heading as="h2" className="f5">
            Pending comments <CounterLabel>{commentsList.length}</CounterLabel>
          </Heading>
        </div>
      </Details.Summary>
      <div className="d-flex flex-column gap-3">
        {commentsList.map(({thread, comment}) => (
          <PendingCommentPreview
            key={comment.id}
            thread={thread}
            comment={comment}
            href={commentHref(comment.id)}
            onNavigateToDiffComment={handleNavigateToDiffComment}
          />
        ))}
      </div>
    </Details>
  )
}
