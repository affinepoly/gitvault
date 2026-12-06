/*
 * Legacy source: packages/diff-lines/components/conversations/ReviewThread.tsx.
 * ReviewThread.module.css is imported unchanged.
 * Kept: the comment list, the reply area (`rounded-bottom-2 p-2 bgColor-inset`) with the
 * "Write a reply" CompactCommentButton that opens the AddCommentEditor (replying, batching on),
 * quote reply into that editor.
 * Changed: the reply goes through ReviewThreadsContext (REST `in_reply_to`); no automated
 * comments, reply limits, focus/dialog-mode handling or analytics.
 */
import {useRef, useState} from 'react'

import type {ReviewThread as Thread} from '../../../views/pulls/review-threads'
import {CompactCommentButton} from '../../commenting/CompactCommentButton'
import {AddCommentEditor} from './AddCommentEditor'
import styles from './ReviewThread.module.css'
import {useReviewThreadsContext} from './ReviewThreadsContext'
import {ReviewThreadComment} from './ReviewThreadComment'

export type ReviewThreadProps = {
  thread: Thread
  shouldLimitHeight?: boolean
  repliesDisabled?: boolean
  headingLevel?: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6'
  commentAnchorPrefix?: string
}

export function ReviewThread({thread, shouldLimitHeight = false, repliesDisabled = false, headingLevel, commentAnchorPrefix}: ReviewThreadProps) {
  const ctx = useReviewThreadsContext()
  const [isReplying, setIsReplying] = useState(false)
  const [quoteReplyText, setQuoteReplyText] = useState<string>()
  const replyButtonRef = useRef<HTMLButtonElement>(null)
  const viewerCanReply = !!ctx?.viewer && !repliesDisabled

  const onQuoteReply = (quotedText: string) => {
    setQuoteReplyText(quotedText)
    setIsReplying(true)
  }

  return (
    <div data-testid="review-thread">
      <div className={styles.ReviewThreadContainer} data-limit-height={shouldLimitHeight}>
        {thread.comments.map((comment, index) => (
          <ReviewThreadComment
            key={comment.id}
            comment={comment}
            index={index}
            isLastChild={index === thread.comments.length - 1}
            onQuoteReply={viewerCanReply ? onQuoteReply : undefined}
            headingLevel={headingLevel}
            anchorPrefix={commentAnchorPrefix}
          />
        ))}
        {viewerCanReply && ctx && (
          <div className="rounded-bottom-2 p-2 bgColor-inset" data-marker-navigation-thread-reply>
            {isReplying ? (
              <AddCommentEditor
                key={quoteReplyText}
                isReplying
                focusOnMount
                commentBatchPending={ctx.hasPendingReview}
                quotedText={quoteReplyText}
                userHref={ctx.userHref}
                issueHref={ctx.issueHref}
                onCancelComment={() => {
                  setIsReplying(false)
                  setQuoteReplyText(undefined)
                  requestAnimationFrame(() => replyButtonRef.current?.focus())
                }}
                onAddComment={(body, mode) => ctx.reply(thread, body, mode)}
              />
            ) : (
              <CompactCommentButton ref={replyButtonRef} onClick={() => setIsReplying(true)}>
                Write a reply
              </CompactCommentButton>
            )}
          </div>
        )}
      </div>
    </div>
  )
}
