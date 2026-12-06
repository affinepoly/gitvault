/*
 * Legacy source: packages/commenting/components/issue-comment/IssueCommentViewer.tsx and
 * IssueCommentHeader.tsx (ActivityHeader + CommentActions + markdown body).
 * Changed: takes plain props built from the REST `issue_comment`; reactions are not shown (the
 * Rust backend does not serve reaction groups); hidden comments can be expanded via the header.
 * Editing swaps the body for the ported CommentBox (legacy IssueCommentEditor).
 */
import {FoldIcon, UnfoldIcon} from '@primer/octicons-react'
import {IconButton} from '@primer/react'
import {clsx} from 'clsx'
import {useState} from 'react'

import {CommentBox} from '../comment-box/CommentBox'
import {MarkdownViewer} from '../markdown-viewer/MarkdownViewer'
import {ActivityHeader, type ActivityData, type CommentAuthorType} from './ActivityHeader'
import {CommentActions} from './CommentActions'
import actionStyles from './CommentActions.module.css'
import styles from './IssueCommentViewer.module.css'

export type IssueCommentViewerData = ActivityData & {
  id: number | string
  body: string
  viewerDidAuthor: boolean
  viewerCanUpdate: boolean
  author: {login: string; avatarUrl: string; profileHref?: string; type?: CommentAuthorType}
}

type Props = {
  comment: IssueCommentViewerData
  commentSubjectAuthorLogin?: string
  onReply?: (quotedText: string) => void
  onSaveBody?: (body: string) => Promise<void>
  issueHref?: (n: number) => string
  userHref?: (login: string) => string
  highlighted?: boolean
}

export function IssueCommentViewer({comment, commentSubjectAuthorLogin, onReply, onSaveBody, issueHref, userHref, highlighted}: Props) {
  const commentHidden = !!comment.minimizedReason || comment.isHidden
  const [isMinimized, setIsMinimized] = useState(commentHidden)
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState(comment.body)
  const [saving, setSaving] = useState(false)

  const save = async () => {
    if (!onSaveBody) return
    setSaving(true)
    try {
      await onSaveBody(draft)
      setEditing(false)
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className={clsx('react-issue-comment', styles.IssueCommentLayout)}>
      <div data-testid={`comment-viewer-outer-box-${comment.id}`} data-highlighted={highlighted || undefined} className={styles.IssueCommentContent}>
        <ActivityHeader
          id={`issuecomment-${comment.id}`}
          comment={comment}
          commentAuthorLogin={comment.author.login}
          commentAuthorType={comment.author.type}
          profileHref={comment.author.profileHref}
          avatarUrl={comment.author.avatarUrl}
          isMinimized={isMinimized}
          viewerDidAuthor={comment.viewerDidAuthor}
          commentSubjectAuthorLogin={commentSubjectAuthorLogin}
          commentSubjectType="issue"
          actions={
            <>
              {commentHidden && (
                <IconButton
                  aria-label={isMinimized ? 'show comment' : 'hide comment'}
                  variant="invisible"
                  size="small"
                  icon={isMinimized ? UnfoldIcon : FoldIcon}
                  onClick={() => setIsMinimized(m => !m)}
                  className={actionStyles.CommentActionsIconButton}
                />
              )}
              <CommentActions url={comment.url} body={comment.body} viewerCanUpdate={comment.viewerCanUpdate} onReplySelect={onReply}
                onEdit={
                  onSaveBody
                    ? () => {
                        setDraft(comment.body)
                        setEditing(true)
                      }
                    : undefined
                }
              />
            </>
          }
        />
        {(!commentHidden || !isMinimized) && (
          <div className={styles.IssueCommentBody}>
            {editing ? (
              <CommentBox
                value={draft}
                onChange={setDraft}
                disabled={saving}
                label="Edit comment"
                saveButtonText="Update comment"
                onSave={() => void save()}
                onCancel={() => setEditing(false)}
                issueHref={issueHref}
                userHref={userHref}
              />
            ) : (
              <MarkdownViewer markdown={comment.body} issueHref={issueHref} userHref={userHref} />
            )}
          </div>
        )}
      </div>
    </div>
  )
}
