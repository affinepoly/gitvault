/*
 * Legacy source: packages/diff-lines/components/conversations/ReviewThreadComment.tsx.
 * ReviewThreadComment.module.css is imported unchanged.
 * Kept: the container and reply markup (`ReviewThreadWrapper` / `ReviewThreadBox` for nested
 * replies, `ReplyWrapper` with the fading border on the last reply, `isReply` inset background),
 * ActivityHeader with the inline avatar and the Pending label, the kebab actions (copy link,
 * copy Markdown, quote reply, edit, delete), editing in place with Cancel / Update, the
 * "Delete comment?" confirmation dialog, the `r{id}` comment anchor.
 * Changed: plain REST review comments instead of the relay fragment; the body is Markdown rendered
 * in the browser (MarkdownViewer, raw HTML is not rendered) instead of server HTML; data and
 * mutations come from ReviewThreadsContext. Not ported: reactions, hide/minimize, block, suggested
 * changes, Copilot feedback, code scanning banners.
 */
import {StopIcon} from '@primer/octicons-react'
import {Button, ConfirmationDialog, Flash} from '@primer/react'
import {clsx} from 'clsx'
import {useState} from 'react'

import type {ThreadComment} from '../../../views/pulls/review-threads'
import {ActivityHeader} from '../../commenting/ActivityHeader'
import {CommentActions} from '../../commenting/CommentActions'
import {CommentBox} from '../../comment-box/CommentBox'
import {MarkdownViewer} from '../../markdown-viewer/MarkdownViewer'
import styles from './ReviewThreadComment.module.css'
import {useReviewThreadsContext} from './ReviewThreadsContext'

export type ReviewThreadCommentProps = {
  comment: ThreadComment
  index: number
  isLastChild?: boolean
  isAnchorable?: boolean
  hideActions?: boolean
  onQuoteReply?: (quotedText: string) => void
  headingLevel?: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6'
  anchorPrefix?: string
}

export function ReviewThreadComment({
  comment,
  index,
  isLastChild = false,
  isAnchorable = true,
  hideActions = false,
  onQuoteReply,
  headingLevel = 'h3',
  anchorPrefix = 'r',
}: ReviewThreadCommentProps) {
  const ctx = useReviewThreadsContext()
  const [isEditing, setIsEditing] = useState(false)
  const [bodyText, setBodyText] = useState(comment.body)
  const [isSubmitting, setIsSubmitting] = useState(false)
  const [errorMessage, setErrorMessage] = useState<string>()
  const [deleteConfirmationVisible, setDeleteConfirmationVisible] = useState(false)

  const isReply = index > 0
  const isNestedReply = index > 1
  const authorLogin = comment.user?.login ?? 'ghost'
  const viewerDidAuthor = !!ctx?.viewer && ctx.viewer.login === authorLogin
  const commentAnchor = `${anchorPrefix}${comment.id}`
  const url = `${ctx?.pullUrl ?? ''}#${commentAnchor}`

  const onSave = async () => {
    if (!ctx || !bodyText.trim()) return
    setIsSubmitting(true)
    setErrorMessage(undefined)
    try {
      await ctx.edit(comment.id, bodyText)
      setIsEditing(false)
    } catch (e) {
      setErrorMessage(e instanceof Error ? e.message : 'Failed to update comment')
    } finally {
      setIsSubmitting(false)
    }
  }

  const onDeleteConfirmed = async (gesture: string) => {
    if (gesture !== 'confirm' || !ctx) {
      setDeleteConfirmationVisible(false)
      return
    }
    try {
      await ctx.remove(comment.id)
    } catch (e) {
      setErrorMessage(e instanceof Error ? e.message : 'Failed to delete comment')
    }
    setDeleteConfirmationVisible(false)
  }

  return (
    <div
      id={isAnchorable ? commentAnchor : undefined}
      tabIndex={-1}
      data-first-thread-comment={index === 0}
      className={clsx(styles.ReviewThreadContainer, isAnchorable && styles.anchorable, isReply && styles.isReply)}
    >
      {isNestedReply && (
        <div className={styles.ReviewThreadWrapper} data-is-reply={isReply}>
          <div className={styles.ReviewThreadBox} />
        </div>
      )}
      <div className={styles.ReviewThreadInnerContainer} data-is-nested-reply={isNestedReply}>
        <ActivityHeader
          avatarUrl={comment.user?.avatar_url ?? ''}
          comment={{
            authorAssociation: String(comment.author_association),
            createdAt: comment.created_at,
            isHidden: false,
            minimizedReason: null,
            repository: ctx?.repository ?? {isPrivate: false, name: '', owner: {login: ''}},
            url,
            state: comment.isPending ? 'PENDING' : undefined,
          }}
          commentAuthorLogin={authorLogin}
          profileHref={comment.user ? ctx?.userHref(authorLogin) : undefined}
          commentSubjectAuthorLogin={ctx?.pullAuthorLogin}
          commentSubjectType="pull request"
          isMinimized={false}
          isReply={isReply}
          headingAs={headingLevel}
          forceInlineAvatar
          noContainerStyles
          actions={
            hideActions || isEditing ? undefined : (
              <CommentActions
                url={url}
                body={comment.body}
                viewerCanUpdate={viewerDidAuthor}
                onReplySelect={onQuoteReply}
                onEdit={() => {
                  setBodyText(comment.body)
                  setIsEditing(true)
                }}
                onDelete={() => setDeleteConfirmationVisible(true)}
              />
            )
          }
        />
      </div>
      {errorMessage && (
        <Flash variant="danger" className="m-3">
          <StopIcon className="mr-2" />
          {errorMessage}
        </Flash>
      )}
      <div className={styles.ReviewThreadWrapper} data-is-reply={isReply}>
        {isReply && <div className={styles.ReplyWrapper} data-is-last-child={isLastChild} />}

        {isEditing ? (
          <div className={clsx('flex-1 min-width-0 pr-2 pt-1 pb-2', isReply ? 'pl-0' : 'pl-2')}>
            <CommentBox
              label="Update comment"
              value={bodyText}
              onChange={setBodyText}
              onSave={() => void onSave()}
              saveButtonText="Update"
              buttonSize="small"
              disabled={isSubmitting}
              minHeightLines={3}
              userHref={ctx?.userHref}
              issueHref={ctx?.issueHref}
              actions={
                <Button size="small" variant="default" onClick={() => setIsEditing(false)}>
                  Cancel
                </Button>
              }
            />
          </div>
        ) : (
          <div className={styles.BodyHTMLContainer} data-is-reply={isReply}>
            <MarkdownViewer
              markdown={comment.body}
              className={clsx(styles.SafeHTMLBox, styles.SafeHTMLBoxWrapped)}
              userHref={ctx?.userHref}
              issueHref={ctx?.issueHref}
            />
            {deleteConfirmationVisible && (
              <ConfirmationDialog
                title="Delete comment?"
                confirmButtonContent="Delete"
                confirmButtonType="danger"
                onClose={gesture => void onDeleteConfirmed(gesture)}
              >
                Are you sure you want to delete this comment?
              </ConfirmationDialog>
            )}
          </div>
        )}
      </div>
    </div>
  )
}
