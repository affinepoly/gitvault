/*
 * Legacy source: packages/pull-requests/components/toolbar/ReviewMenuButton.tsx.
 * ReviewMenuButton.module.css is imported unchanged.
 * Kept: the primary "Submit review" / "Submit comments" button (short label in narrow
 * containers) with the pending comment count and the trailing triangle, opening the anchored
 * review menu, or the dialog below 768px.
 * Changed: no analytics.
 */
import {TriangleDownIcon} from '@primer/octicons-react'
import {Button} from '@primer/react'
import {clsx} from 'clsx'
import {useRef, useState} from 'react'

import {ReviewMenu, type ReviewMenuOverlayMode, type ReviewMenuProps} from './ReviewMenu'
import {allowedNonCommentReviewTypes, getAllowedReviewMode} from './review-mode'
import styles from './ReviewMenuButton.module.css'

export interface ReviewMenuButtonProps extends Omit<ReviewMenuProps, 'overlayMode' | 'onOverlayModeChange' | 'anchorRef'> {
  size?: 'small' | 'medium'
  className?: string
}

export function ReviewMenuButton({size = 'small', className, ...menuProps}: ReviewMenuButtonProps) {
  const [overlayMode, setOverlayMode] = useState<ReviewMenuOverlayMode>('closed')
  const anchorRef = useRef<HTMLButtonElement>(null)
  const viewerIsAuthor = menuProps.pullRequestAuthorLogin === menuProps.currentUserLogin
  const allowedReviewMode = getAllowedReviewMode({
    pullRequestState: menuProps.pullRequestState,
    viewerAllowedNonCommentReviewTypes: allowedNonCommentReviewTypes({viewerIsAuthor, signedIn: !!menuProps.currentUserLogin}),
    viewerIsAuthor,
  })
  const allowedReviewModeCapitalized = allowedReviewMode.charAt(0).toUpperCase() + allowedReviewMode.slice(1)
  const totalPendingComments = menuProps.pendingComments.length

  const handleToggleReviewDialog = () => {
    if (overlayMode === 'closed') setOverlayMode(window.innerWidth < 768 ? 'dialog' : 'anchored')
    else setOverlayMode('closed')
  }

  return (
    <>
      <Button
        count={totalPendingComments ? totalPendingComments : undefined}
        className={clsx(styles.ReviewMenuButton, className)}
        trailingAction={TriangleDownIcon}
        variant="primary"
        onClick={handleToggleReviewDialog}
        size={size}
        ref={anchorRef}
      >
        <span className={styles.submitTextFull}>Submit {allowedReviewMode}</span>
        <span className={styles.submitTextShort}>{allowedReviewModeCapitalized}</span>
      </Button>
      <ReviewMenu {...menuProps} anchorRef={anchorRef} overlayMode={overlayMode} onOverlayModeChange={setOverlayMode} />
    </>
  )
}
