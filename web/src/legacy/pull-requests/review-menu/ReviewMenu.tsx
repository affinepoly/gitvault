/*
 * Legacy source: packages/pull-requests/components/review-menu/ReviewMenu.tsx and
 * ReviewMenuContent.tsx. ReviewMenu.module.css and ReviewMenuContent.module.css are imported
 * unchanged.
 * Kept: the AnchoredOverlay (width xlarge, fullscreen when narrow) titled "Finish your review" /
 * "Finish your comments" with the expand button (when comments are pending) and close button,
 * the dialog variant on the right, the body (review summary comment box, review type radios,
 * pending comments) and the footer (Discard, Cancel, Submit); the submit / discard state machine,
 * `submitDisabled`, the discard confirm(), error messages from the server, and after a submit the
 * jump to the new review in the Conversation tab (legacy `redirectUrl`).
 * Changed: submit and discard call the REST pending review endpoints through the props; the review
 * draft is kept in component state (legacy persisted it in localStorage); the ported CommentBox
 * stands in for ConversationCommentBox, so Mod+Enter is caught on the body wrapper.
 */
import {MaximizeIcon, XIcon} from '@primer/octicons-react'
import {AnchoredOverlay, Dialog, Heading, IconButton, Stack} from '@primer/react'
import {useCallback, useState, type RefObject} from 'react'

import type {Review} from '../../../api/pulls'
import type {ReviewThread, ThreadComment} from '../../../views/pulls/review-threads'
import type {PullRequestStateType} from '../../../views/pulls/pull-state'
import {CommentBox} from '../../comment-box/CommentBox'
import styles from './ReviewMenu.module.css'
import contentStyles from './ReviewMenuContent.module.css'
import {ReviewCommentsSection} from './ReviewCommentsSection'
import {ReviewMenuFooter} from './ReviewMenuFooter'
import {
  allowedNonCommentReviewTypes,
  effectiveReviewEvent,
  getAllowedReviewMode,
  isSubmitDisabled,
  menuTitle,
  ReviewEvent,
  type ReviewEventType,
} from './review-mode'
import {ReviewTypeSelector} from './ReviewTypeSelector'

export type ReviewMenuOverlayMode = 'closed' | 'dialog' | 'anchored'

export interface ReviewMenuProps {
  currentUserLogin: string
  pullRequestAuthorLogin?: string
  pullRequestState: PullRequestStateType
  viewerCanWriteToRepo: boolean
  pendingComments: Array<{thread: ReviewThread; comment: ThreadComment}>
  hasPendingReview: boolean
  commentHref: (commentId: number) => string
  onSubmit: (event: ReviewEventType, body: string) => Promise<Review>
  onDiscard: () => Promise<void>
  onSubmitted: (review: Review | null) => void
  overlayMode: ReviewMenuOverlayMode
  onOverlayModeChange: (open: ReviewMenuOverlayMode) => void
  anchorRef: RefObject<HTMLElement | null>
}

export function ReviewMenu({
  currentUserLogin,
  pullRequestAuthorLogin,
  pullRequestState,
  viewerCanWriteToRepo,
  pendingComments,
  hasPendingReview,
  commentHref,
  onSubmit,
  onDiscard,
  onSubmitted,
  overlayMode,
  onOverlayModeChange,
  anchorRef,
}: ReviewMenuProps) {
  const viewerIsAuthor = pullRequestAuthorLogin === currentUserLogin
  const viewerAllowedNonCommentReviewTypes = allowedNonCommentReviewTypes({viewerIsAuthor, signedIn: !!currentUserLogin})
  const [reviewSubmissionState, setReviewSubmissionState] = useState<'idle' | 'submitting' | 'canceling'>('idle')
  const [errorMessage, setErrorMessage] = useState<string | undefined>()
  const [reviewEvent, setReviewEvent] = useState<ReviewEventType>(ReviewEvent.comment)
  const [reviewBody, setReviewBody] = useState('')
  const reviewMode = getAllowedReviewMode({pullRequestState, viewerAllowedNonCommentReviewTypes, viewerIsAuthor})
  const event = effectiveReviewEvent(reviewMode, reviewEvent)
  const totalPendingComments = pendingComments.length
  const hasPendingReviews = hasPendingReview

  const submitDisabled = isSubmitDisabled({
    submitting: reviewSubmissionState === 'submitting',
    hasReviewBody: !!reviewBody.trim(),
    event,
    pendingCount: totalPendingComments,
  })

  const reset = () => {
    setReviewSubmissionState('idle')
    setErrorMessage(undefined)
    setReviewEvent(ReviewEvent.comment)
    setReviewBody('')
  }

  const handleReviewSubmit = async () => {
    if (submitDisabled) return
    setErrorMessage(undefined)
    setReviewSubmissionState('submitting')
    try {
      const review = await onSubmit(event, reviewBody)
      onOverlayModeChange('closed')
      reset()
      onSubmitted(review)
    } catch (e) {
      setReviewSubmissionState('idle')
      setErrorMessage(e instanceof Error ? e.message : String(e))
    }
  }

  const handleReviewCancel = async () => {
    if (!hasPendingReviews) return
    if (!confirm('Are you sure you want to cancel? You will lose all your pending comments.')) return
    setErrorMessage(undefined)
    setReviewSubmissionState('canceling')
    try {
      await onDiscard()
      onOverlayModeChange('closed')
      reset()
      onSubmitted(null)
    } catch (e) {
      setReviewSubmissionState('idle')
      setErrorMessage(e instanceof Error ? e.message : String(e))
    }
  }

  const title = menuTitle(reviewMode)
  const handleCloseReviewDialog = useCallback(() => onOverlayModeChange('closed'), [onOverlayModeChange])

  const reviewMenuBody = (
    // eslint-disable-next-line jsx-a11y/no-static-element-interactions -- Mod+Enter submits (legacy ScopedCommands)
    <div
      className="d-flex flex-column"
      onKeyDown={e => {
        if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
          e.preventDefault()
          void handleReviewSubmit()
        }
      }}
    >
      <CommentBox
        label="Add review comment"
        className={contentStyles.CommentBoxContainer}
        value={reviewBody}
        onChange={setReviewBody}
        placeholder="Leave a comment"
        minHeightLines={4}
      />
      <ReviewTypeSelector
        pullRequestState={pullRequestState}
        reviewEvent={reviewEvent}
        viewerAllowedNonCommentReviewTypes={viewerAllowedNonCommentReviewTypes}
        viewerCanWriteToRepo={viewerCanWriteToRepo}
        viewerIsAuthor={viewerIsAuthor}
        handleReviewEventChange={v => v && setReviewEvent(v as ReviewEventType)}
      />
      <ReviewCommentsSection commentsList={pendingComments} commentHref={commentHref} handleNavigateToDiffComment={handleCloseReviewDialog} />
    </div>
  )

  const reviewMenuFooter = (
    <ReviewMenuFooter
      errorMessage={errorMessage}
      hasPendingReviews={hasPendingReviews}
      reviewSubmissionState={reviewSubmissionState}
      handleReviewCancel={() => void handleReviewCancel()}
      handleCloseReviewDialog={handleCloseReviewDialog}
      handleReviewSubmit={() => void handleReviewSubmit()}
      submitDisabled={submitDisabled}
      reviewMode={reviewMode}
    />
  )

  return (
    <>
      <AnchoredOverlay
        open={overlayMode === 'anchored'}
        anchorRef={anchorRef}
        width="xlarge"
        onClose={handleCloseReviewDialog}
        variant={{regular: 'anchored', narrow: 'fullscreen'}}
        renderAnchor={null}
        focusZoneSettings={{disabled: true}}
        overlayProps={{role: 'dialog', 'aria-labelledby': 'anchored-review-title', 'aria-modal': 'true'}}
      >
        <Stack direction="horizontal" align="center" justify="space-between" className="py-2 border-bottom pl-3 pr-2">
          <Heading as="h1" className="flex-1 f5" variant="small" id="anchored-review-title">
            {title}
          </Heading>
          <Stack direction="horizontal" align="center" gap="none">
            {hasPendingReviews && (
              <IconButton
                icon={MaximizeIcon}
                className={styles.ExpandSection}
                variant="invisible"
                aria-label="Expand this section"
                onClick={() => onOverlayModeChange('dialog')}
              />
            )}
            <IconButton icon={XIcon} variant="invisible" aria-label="Close" onClick={handleCloseReviewDialog} />
          </Stack>
        </Stack>
        <div className={styles.AnchoredReviewBody}>{reviewMenuBody}</div>
        <div className="p-3 border-top">{reviewMenuFooter}</div>
      </AnchoredOverlay>

      {overlayMode === 'dialog' && (
        <Dialog
          onClose={handleCloseReviewDialog}
          returnFocusRef={anchorRef}
          aria-label="Review changes"
          position={{narrow: 'fullscreen', regular: 'right', wide: 'right'}}
          title={title}
          renderFooter={() => <Dialog.Footer>{reviewMenuFooter}</Dialog.Footer>}
        >
          {reviewMenuBody}
        </Dialog>
      )}
    </>
  )
}
