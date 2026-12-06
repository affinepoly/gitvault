/*
 * "Add a comment" composer under the timeline. Legacy source:
 * packages/commenting/components/issue-comment/IssueCommentComposer.tsx (classic layout:
 * `issue_inline_avatars` off, not sticky) with the IssueActions close/reopen button.
 * Also packages/issue-viewer/components/SignedOutBanner.tsx for signed-out visitors.
 *
 * Changed: plain props and callbacks instead of Relay mutations; no draft persistence in
 * localStorage, contributor footer, resize handle or sticky/collapsed modes; the sign-up button of
 * the signed-out banner is dropped (the backend has no sign-up).
 */
import {LockIcon} from '@primer/octicons-react'
import {Flash, Heading, Link} from '@primer/react'
import {useImperativeHandle, useRef, useState} from 'react'

import {CommentBox, type CommentBoxHandle} from '../comment-box/CommentBox'
import {GitVaultAvatar} from '../gitvault-avatar/GitVaultAvatar'
import {IssueActions, type IssueState} from '../issue-actions/IssueActions'
import signedOutStyles from '../issue-viewer/SignedOutBanner.module.css'
import styles from './IssueCommentComposer.module.css'
import sharedStyles from './Shared.module.css'

export type IssueCommentComposerHandle = {appendText: (text: string) => void; focus: () => void}

type Props = {
  viewer: {login: string; avatarUrl: string; profileHref?: string}
  /** Issue state for the close/reopen button; omit for pull requests (they bring their own actions). */
  issueState?: IssueState
  stateReason?: string | null
  locked?: boolean
  viewerCanClose?: boolean
  onComment: (body: string) => Promise<void>
  onStateChange?: (state: 'open' | 'closed', reason: 'completed' | 'not_planned' | 'reopened', comment: string) => Promise<void>
  issueHref?: (n: number) => string
  userHref?: (login: string) => string
  extraActions?: React.ReactNode
  ref?: React.Ref<IssueCommentComposerHandle>
}

export function IssueCommentComposer({
  viewer,
  issueState,
  stateReason,
  locked = false,
  viewerCanClose = true,
  onComment,
  onStateChange,
  issueHref,
  userHref,
  extraActions,
  ref,
}: Props) {
  const [body, setBody] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<string>()
  const boxRef = useRef<CommentBoxHandle>(null)

  useImperativeHandle(ref, () => ({
    appendText: (text: string) => boxRef.current?.appendText(text),
    focus: () => boxRef.current?.focus(),
  }))

  const run = async (fn: () => Promise<void>) => {
    setSubmitting(true)
    setError(undefined)
    try {
      await fn()
      setBody('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Something went wrong')
    } finally {
      setSubmitting(false)
    }
  }

  const actions =
    issueState && onStateChange ? (
      <IssueActions
        state={issueState}
        stateReason={stateReason}
        hasComment={body.trim().length > 0}
        disabled={submitting}
        viewerCanClose={viewerCanClose}
        viewerCanReopen={viewerCanClose}
        onStateChange={(state, reason) => void run(() => onStateChange(state, reason, body))}
      />
    ) : null

  return (
    <div data-testid="issue-viewer-comment-composer" id="issue-comment-composer" className={styles.commentComposerWrapper}>
      <div className={styles.commentComposer}>
        <Link href={viewer.profileHref} aria-label={`@${viewer.login}'s profile`} className={styles.avatarLink}>
          <GitVaultAvatar size={40} src={viewer.avatarUrl} alt={`@${viewer.login}`} />
        </Link>
        <Heading id="comment-composer-heading" as="h2" className={styles.heading}>
          Add a comment
        </Heading>
        <div className={styles.commentBoxWrapper}>
          {locked ? (
            <ReadonlyCommentBox reason="This conversation has been locked and limited to collaborators." />
          ) : (
            <CommentBox
              ref={boxRef}
              placeholder="Use Markdown to format your comment"
              label="new Comment"
              labelledBy="comment-composer-heading"
              disabled={submitting}
              value={body}
              onChange={setBody}
              actions={
                <>
                  {extraActions}
                  {actions}
                </>
              }
              saveButtonText="Comment"
              onSave={() => void run(() => onComment(body))}
              buttonSize="medium"
              className={sharedStyles.CommentBox}
              issueHref={issueHref}
              userHref={userHref}
            />
          )}
          {error && <Flash variant="danger">{error}</Flash>}
        </div>
      </div>
    </div>
  )
}

/** Legacy comment-box/components/ReadonlyCommentBox.tsx, reduced to the lock message. */
function ReadonlyCommentBox({reason}: {reason: string}) {
  return (
    <Flash variant="default" data-testid="readonly-comment-box">
      <LockIcon /> {reason}
    </Flash>
  )
}

export function SignedOutBanner({signInHref}: {signInHref: string}) {
  return (
    <Flash variant="warning" className={signedOutStyles.signedOutBanner}>
      <span>
        <strong>Sign in to join this conversation on GitVault.</strong>{' '}
      </span>
      <Link href={signInHref}>Sign in to comment</Link>
    </Flash>
  )
}
