/*
 * Legacy source: packages/pull-requests/components/review-menu/ReviewMenuFooter.tsx (unchanged
 * apart from imports). ReviewMenuFooter.module.css is imported unchanged.
 */
import {StopIcon} from '@primer/octicons-react'
import {Button, Flash, Stack} from '@primer/react'
import {KeybindingHint} from '@primer/react/experimental'

import type {ReviewMode} from './review-mode'
import styles from './ReviewMenuFooter.module.css'

type ReviewMenuFooterProps = {
  errorMessage?: string
  handleReviewCancel: () => void
  handleCloseReviewDialog: () => void
  handleReviewSubmit: () => void
  hasPendingReviews: boolean
  submitDisabled?: boolean
  reviewMode: ReviewMode
  reviewSubmissionState: 'idle' | 'submitting' | 'canceling'
}

export function ReviewMenuFooter({
  errorMessage,
  handleReviewCancel,
  handleCloseReviewDialog,
  handleReviewSubmit,
  hasPendingReviews,
  submitDisabled,
  reviewMode,
  reviewSubmissionState,
}: ReviewMenuFooterProps) {
  const isCancelling = reviewSubmissionState === 'canceling'
  const isSubmitting = reviewSubmissionState === 'submitting'

  return (
    <>
      {errorMessage && (
        <Flash className={styles.ErrorMessage} variant="danger">
          <StopIcon className="mr-2" />
          {errorMessage}
        </Flash>
      )}
      <div className="d-flex flex-row flex-1 flex-items-center flex-justify-between gap-2">
        {hasPendingReviews ? (
          <Button disabled={isCancelling || isSubmitting} loading={isCancelling} onClick={handleReviewCancel} tabIndex={0} variant="danger">
            <Stack direction="horizontal" align="center">
              Discard {reviewMode}
            </Stack>
          </Button>
        ) : (
          <div />
        )}
        <div className="d-flex flex-row gap-2">
          <Button onClick={handleCloseReviewDialog} disabled={isCancelling || isSubmitting}>
            Cancel
          </Button>
          <Button
            disabled={submitDisabled || isSubmitting}
            variant="primary"
            onClick={handleReviewSubmit}
            loading={isSubmitting}
            className={styles.SubmitReviewButton}
            trailingVisual={<KeybindingHint keys="Mod+enter" />}
          >
            <div className="d-flex flex-row flex-justify-center">Submit {reviewMode}</div>
          </Button>
        </div>
      </div>
    </>
  )
}
