/*
 * Legacy source: packages/diff-lines/components/conversations/AddCommentEditor.tsx
 * (AddCommentEditorNotDiffLines). AddCommentEditor.module.css is imported unchanged.
 * Kept: the buttons and their order with batching on (Cancel, "Comment" / "Reply" for a single
 * comment while no review is pending, and the primary "Start a review" / "Add review comment"),
 * Escape closes an empty editor, the error flash below the editor.
 * Changed: the ported CommentBox stands in for ConversationCommentBox; the draft is kept in
 * component state (no localStorage persistence); no suggested changes, quota banner, or
 * "Reply and resolve" (behind a feature flag in legacy).
 */
import {StopIcon} from '@primer/octicons-react'
import {Button, Flash} from '@primer/react'
import {clsx} from 'clsx'
import {useEffect, useRef, useState} from 'react'

import {CommentBox, type CommentBoxHandle} from '../../comment-box/CommentBox'
import styles from './AddCommentEditor.module.css'
import type {CommentMode} from './ReviewThreadsContext'

export type AddCommentEditorProps = {
  onAddComment: (body: string, mode: CommentMode) => Promise<void>
  onCancelComment?: () => void
  isReplying?: boolean
  condensed?: boolean
  focusOnMount?: boolean
  commentBatchPending: boolean
  quotedText?: string
  className?: string
  userHref?: (login: string) => string
  issueHref?: (n: number) => string
}

export function AddCommentEditor({
  onAddComment,
  onCancelComment,
  isReplying = false,
  condensed = false,
  focusOnMount = false,
  commentBatchPending,
  quotedText,
  className,
  userHref,
  issueHref,
}: AddCommentEditorProps) {
  const [commentText, setCommentText] = useState(quotedText ?? '')
  const [submitting, setSubmitting] = useState<CommentMode | null>(null)
  const [errorMessage, setErrorMessage] = useState<string>()
  const editorRef = useRef<CommentBoxHandle>(null)

  useEffect(() => {
    if (focusOnMount) editorRef.current?.focus()
  }, [focusOnMount])

  const inactive = submitting !== null || commentText.trim().length === 0
  const submit = async (mode: CommentMode) => {
    if (inactive) return
    setSubmitting(mode)
    setErrorMessage(undefined)
    try {
      await onAddComment(commentText, mode)
      setCommentText('')
      onCancelComment?.()
    } catch (e) {
      setErrorMessage(e instanceof Error ? e.message : 'Could not add the comment')
    } finally {
      setSubmitting(null)
    }
  }

  return (
    // eslint-disable-next-line jsx-a11y/no-static-element-interactions -- legacy Escape handling
    <div
      className={clsx(styles.AddCommentEditor, className)}
      onKeyDown={event => {
        if (event.key === 'Escape' && !commentText.trim()) {
          event.preventDefault()
          onCancelComment?.()
        } else {
          event.stopPropagation()
        }
      }}
    >
      <CommentBox
        ref={editorRef}
        label="Add diff comment"
        value={commentText}
        onChange={setCommentText}
        onSave={() => void submit('review')}
        saveButtonText={commentBatchPending ? 'Add review comment' : 'Start a review'}
        disabled={submitting !== null}
        buttonSize="small"
        minHeightLines={condensed ? 3 : 5}
        userHref={userHref}
        issueHref={issueHref}
        className={clsx(styles.ConversationCommentBox, (condensed || isReplying) && styles.hideMarkdownFooter, isReplying && styles.isReplying, condensed && styles.condensed)}
        actions={
          <>
            {onCancelComment && (
              <Button size="small" variant="default" onClick={onCancelComment}>
                Cancel
              </Button>
            )}
            {!commentBatchPending && (
              <Button size="small" variant="default" onClick={() => void submit('single')} inactive={inactive} loading={submitting === 'single'}>
                {isReplying ? 'Reply' : 'Comment'}
              </Button>
            )}
          </>
        }
      />
      {errorMessage && (
        <Flash variant="danger" className="mt-2">
          <StopIcon className="mr-2" />
          {errorMessage}
        </Flash>
      )}
    </div>
  )
}
