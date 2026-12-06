/*
 * Legacy sources: packages/pull-requests/components/comments/ThreadPreview.tsx, ThreadHeader.tsx
 * and CommentLayout.tsx (a review thread in the Conversation tab). CommentLayout.module.css and
 * ThreadHeader.module.css are imported unchanged.
 * Kept: the CommentLayout card (muted header, flush body), ThreadHeader → ConversationHeader with
 * the path, "Line N" / "Lines A - B", Resolved / Outdated labels, jump-to-diff link and the
 * resolve / unresolve icon button, "{login} marked this conversation as resolved.", resolved
 * threads collapsed, the static diff preview of the commented line(s), and the thread with its
 * replies (the `prs_docked_comments_replies` layout: ReviewThread plus a reply composer).
 * Changed: data from the REST review comments (diff preview from `diff_hunk`), mutations through
 * ReviewThreadsContext; no resolution reasons or Copilot threads.
 */
import {CheckCircleFillIcon, CheckCircleIcon, StopIcon} from '@primer/octicons-react'
import {Flash, IconButton} from '@primer/react'
import {clsx} from 'clsx'
import {useState, type ReactNode} from 'react'

import {hunkPreview, threadRowCount, type ReviewThread as Thread} from '../../../views/pulls/review-threads'
import {StaticUnifiedDiffPreview} from '../../diff-lines/conversations/StaticUnifiedDiffPreview'
import {ReviewThread} from '../../diff-lines/conversations/ReviewThread'
import {useReviewThreadsContext} from '../../diff-lines/conversations/ReviewThreadsContext'
import commentLayoutStyles from './CommentLayout.module.css'
import {ConversationHeader} from './ConversationHeader'
import styles from './ThreadHeader.module.css'

export function CommentLayout({header, children, className, flushBody, id}: {header: ReactNode; children?: ReactNode; className?: string; flushBody?: boolean; id?: string}) {
  return (
    <article className={clsx(commentLayoutStyles.container, className)} id={id}>
      <div className={commentLayoutStyles.header}>{header}</div>
      {!!children && <div className={clsx(commentLayoutStyles.body, flushBody && commentLayoutStyles.flushBody)}>{children}</div>}
    </article>
  )
}

function ThreadHeader({
  thread,
  href,
  isCollapsed,
  onToggleCollapsed,
  headingLevel,
}: {
  thread: Thread
  href: string
  isCollapsed: boolean
  onToggleCollapsed: (collapsed: boolean) => void
  headingLevel?: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6'
}) {
  const ctx = useReviewThreadsContext()
  const [errorMessage, setErrorMessage] = useState<string>()
  const isResolved = thread.isResolved

  const toggleResolved = async () => {
    if (!ctx) return
    try {
      await ctx.setResolved(thread, !isResolved)
      onToggleCollapsed(!isResolved)
    } catch (e) {
      const what = isResolved ? 'Failed to unresolve thread' : 'Failed to resolve thread'
      setErrorMessage(e instanceof Error && e.message ? `${what}: ${e.message}` : what)
    }
  }

  return (
    <>
      <ConversationHeader
        href={href}
        isCollapsed={isCollapsed}
        isOutdated={thread.isOutdated}
        isResolved={isResolved}
        startLine={thread.startLine}
        line={thread.line}
        path={thread.path}
        onToggleCollapsed={() => onToggleCollapsed(!isCollapsed)}
        headingLevel={headingLevel}
        rightSideContent={
          ctx?.viewer ? (
            <IconButton
              aria-label={isResolved ? 'Unresolve conversation' : 'Resolve conversation'}
              tooltipDirection="sw"
              icon={isResolved ? CheckCircleFillIcon : CheckCircleIcon}
              data-thread-resolved={isResolved}
              className={styles.ThreadHeaderIconButton}
              variant="invisible"
              onClick={() => void toggleResolved()}
            />
          ) : null
        }
      />
      {isResolved && thread.resolvedBy && (
        <div className="fgColor-muted f6 mt-1">
          <span>
            <b>{thread.resolvedBy}</b> marked this conversation as resolved.
          </span>
        </div>
      )}
      {errorMessage && (
        <Flash variant="danger" className="m-2">
          <StopIcon className="mr-2" />
          {errorMessage}
        </Flash>
      )}
    </>
  )
}

export function ThreadPreview({thread, href, headingLevel = 'h3', tabSize = 4}: {thread: Thread; href: string; headingLevel?: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6'; tabSize?: number}) {
  const [isCollapsed, setIsCollapsed] = useState(thread.isResolved)
  const diffLinesForPreview = hunkPreview(thread.diffHunk, threadRowCount(thread))

  return (
    <CommentLayout
      flushBody
      header={<ThreadHeader thread={thread} href={href} isCollapsed={isCollapsed} onToggleCollapsed={setIsCollapsed} headingLevel={headingLevel} />}
    >
      {!isCollapsed && (
        <>
          {diffLinesForPreview.length > 0 && (
            <div className="border-bottom borderColor-muted overflow-x-auto">
              <StaticUnifiedDiffPreview diffTableClassName="border-0" diffLines={diffLinesForPreview} className="m-0 border-0" tabSize={tabSize} />
            </div>
          )}
          <ReviewThread thread={thread} headingLevel="h4" />
        </>
      )}
    </CommentLayout>
  )
}
