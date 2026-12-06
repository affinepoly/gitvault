/*
 * Legacy source: packages/diff-lines/components/conversations/InlineReviewThread.tsx.
 * InlineReviewThread.module.css is imported unchanged.
 * Kept: the `rounded-2 bgColor-default` card with ReviewThreadHeader, collapse (resolved threads
 * start collapsed, resolving collapses, unresolving expands), the error flash, the ReviewThread,
 * and the resolve row (`p-2 border-top`): "Resolve comment" / "Unresolve comment" with the
 * "{login} marked this thread as resolved" note.
 * Changed: resolve / unresolve go through ReviewThreadsContext (a proposed REST endpoint); no
 * automated-review actions, resolution reasons or unified batch actions.
 */
import {StopIcon} from '@primer/octicons-react'
import {Button, Flash} from '@primer/react'
import {useState} from 'react'

import type {ReviewThread as Thread} from '../../../views/pulls/review-threads'
import {ReviewThread} from './ReviewThread'
import {ReviewThreadHeader} from './ReviewThreadHeader'
import {useReviewThreadsContext} from './ReviewThreadsContext'

const ariaLabelDate = (d: Date) => d.toLocaleDateString('en-US', {month: 'short', day: 'numeric', year: 'numeric'})

export function InlineReviewThread({thread, isFirstThread}: {thread: Thread; isFirstThread?: boolean}) {
  const ctx = useReviewThreadsContext()
  const [isCollapsed, setIsCollapsed] = useState(thread.isResolved)
  const [errorMessage, setErrorMessage] = useState<string>()

  if (thread.comments.length === 0) return null

  const isThreadResolved = thread.isResolved
  const firstSubmittedComment = thread.comments.find(c => !c.isPending)
  const isResolveable = !!ctx?.viewer && !!firstSubmittedComment
  const first = thread.comments[0]
  const authorLogin = first?.user?.login ?? 'Unknown Author'
  const label = (action: 'Resolve' | 'Unresolve') =>
    first ? `${action} ${authorLogin}'s comment, ${ariaLabelDate(new Date(first.created_at))}` : `${action} comment`

  const setResolved = async (resolved: boolean) => {
    if (!ctx) return
    setErrorMessage(undefined)
    try {
      await ctx.setResolved(thread, resolved)
      setIsCollapsed(resolved)
    } catch (e) {
      const what = resolved ? 'Failed to resolve thread' : 'Failed to unresolve thread'
      setErrorMessage(e instanceof Error && e.message ? `${what}: ${e.message}` : what)
    }
  }

  return (
    <div className="rounded-2 bgColor-default">
      <ReviewThreadHeader thread={thread} isCollapsed={isCollapsed} isFirstThread={isFirstThread} onToggleCollapsed={() => setIsCollapsed(c => !c)} />
      {errorMessage && (
        <Flash variant="danger" className="m-2">
          <StopIcon className="mr-2" />
          {errorMessage}
        </Flash>
      )}
      {!isCollapsed && (
        <>
          <ReviewThread thread={thread} />
          {isResolveable && (
            <div className="d-flex flex-items-center p-2 border-top flex-wrap">
              {isThreadResolved ? (
                <Button aria-label={label('Unresolve')} onClick={() => void setResolved(false)} className="mr-2">
                  Unresolve comment
                </Button>
              ) : (
                <Button aria-label={label('Resolve')} onClick={() => void setResolved(true)} className="mr-2">
                  Resolve comment
                </Button>
              )}
              {isThreadResolved && thread.resolvedBy && (
                <span className="fgColor-muted f6">
                  <b>{thread.resolvedBy}</b> marked this thread as resolved
                </span>
              )}
            </div>
          )}
        </>
      )}
    </div>
  )
}
