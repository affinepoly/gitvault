/*
 * Legacy source: packages/pull-requests/components/comments/PendingCommentPreview.tsx.
 * PendingCommentPreview.module.css is imported unchanged.
 * Kept: the bordered card with ConversationHeader (path, line, collapse, jump to the diff), the
 * static diff preview of the commented line, "N previous comments" and the comment body.
 * Changed: the body is Markdown rendered in the browser (MarkdownViewer) instead of server HTML;
 * the preview rows come from the REST `diff_hunk`; PreviewAuthors avatars are not shown.
 */
import {ChevronRightIcon} from '@primer/octicons-react'
import {Button} from '@primer/react'
import {clsx} from 'clsx'
import {memo, useState} from 'react'

import {hunkPreview, threadRowCount, type ReviewThread, type ThreadComment} from '../../../views/pulls/review-threads'
import {StaticUnifiedDiffPreview} from '../../diff-lines/conversations/StaticUnifiedDiffPreview'
import {MarkdownViewer} from '../../markdown-viewer/MarkdownViewer'
import {ConversationHeader} from './ConversationHeader'
import styles from './PendingCommentPreview.module.css'

interface PendingCommentPreviewProps {
  thread: ReviewThread
  comment: ThreadComment
  href: string
  onNavigateToDiffComment?: () => void
  tabSize?: number
}

export const PendingCommentPreview = memo(function PendingCommentPreviewComponent({thread, comment, href, onNavigateToDiffComment, tabSize}: PendingCommentPreviewProps) {
  const [isCollapsed, setIsCollapsed] = useState(false)
  const previousCommentCount = Math.max(thread.comments.findIndex(c => c.id === comment.id), 0)
  const previousCommentText = `${previousCommentCount} previous ${previousCommentCount === 1 ? 'comment' : 'comments'}`

  return (
    <div className="border rounded-2 d-flex flex-column">
      <ConversationHeader
        isCollapsed={isCollapsed}
        isOutdated={thread.isOutdated}
        isResolved={thread.isResolved}
        line={thread.line}
        path={thread.path}
        href={href}
        onNavigateToDiffComment={onNavigateToDiffComment}
        onToggleCollapsed={() => setIsCollapsed(collapsed => !collapsed)}
      />
      {!isCollapsed && (
        <>
          <div className="border-bottom borderColor-muted overflow-x-auto">
            <StaticUnifiedDiffPreview
              diffTableClassName="border-0"
              diffLines={hunkPreview(thread.diffHunk, threadRowCount(thread))}
              className="m-0 border-0"
              tabSize={tabSize || 4}
            />
          </div>
          {previousCommentCount > 0 && (
            <div className="my-2 px-2">
              <Button as="a" href={href} aria-label="View comment in diff" size="small" trailingVisual={ChevronRightIcon} variant="invisible" onClick={onNavigateToDiffComment}>
                <span>{previousCommentText}</span>
              </Button>
            </div>
          )}
          <MarkdownViewer markdown={comment.body} className={clsx(styles.commentBody)} />
        </>
      )}
    </div>
  )
})
