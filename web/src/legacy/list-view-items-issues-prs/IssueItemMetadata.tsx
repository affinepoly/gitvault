// Legacy source: packages/list-view-items-issues-prs/components/IssueItemMetadata.tsx (also used for pull
// requests, like PullRequestItemMetadata.tsx). Changed: reads RowData instead of the Relay fragment; linked
// pull requests and reaction sorts need data the REST list does not return and are not rendered.
import {CommentIcon} from '@primer/octicons-react'

import {ListItemMetadata} from '../list-view/ListItem/Metadata'
import {Assignees} from './assignees/Assignees'
import issueItemStyles from './IssueItem.module.css'
import styles from './IssueItemMetadata.module.css'
import type {RowData} from './types'

export type IssueItemMetadataProps = {
  data: Pick<RowData, 'totalCommentsCount' | 'assignees'>
  showAssignees?: boolean
  showCommentCount?: boolean
  showCommentZeroCount?: boolean
  /** Href getter for the assignee links (`assignee:<login>` query). */
  getAssigneeHref: (login: string) => string
}

export const IssueItemMetadata = ({
  data,
  getAssigneeHref,
  showAssignees = true,
  showCommentCount = true,
  showCommentZeroCount = false,
}: IssueItemMetadataProps) => {
  const commentCount = data.totalCommentsCount ?? 0
  const commentAriaLabel = commentCount > 0 ? ` ${commentCount} comment${commentCount > 1 ? 's' : ''};` : ''
  const showCommentCountMetadata = showCommentCount && (showCommentZeroCount || commentCount > 0)

  return (
    <>
      <ListItemMetadata aria-label={commentAriaLabel} data-testid="list-row-comments" className={styles.ListItemMetadata_0}>
        {showCommentCountMetadata && (
          <div className={issueItemStyles.commentCountContainer}>
            <CommentIcon size={16} /> <span className="ml-1">{commentCount}</span>
            <span className="sr-only">{commentCount === 1 ? ' comment' : ' comments'}</span>
          </div>
        )}
      </ListItemMetadata>
      {showAssignees && (
        <ListItemMetadata data-testid="list-row-assignees" alignment="right" className={styles.ListItemMetadata_0}>
          <Assignees assignees={data.assignees} filter="users" getAssigneeHref={getAssigneeHref} />
        </ListItemMetadata>
      )}
    </>
  )
}
