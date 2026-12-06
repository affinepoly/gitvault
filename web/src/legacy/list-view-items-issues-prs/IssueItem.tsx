// Legacy sources: packages/list-view-items-issues-prs/components/IssueItem.tsx and PullRequestItem.tsx, whose
// render trees are the same apart from the issue type indicator and blocked-by badge (not modelled here).
// Changed: one component over RowData instead of two Relay-backed ones; unread indicators are not modelled.
import {ListItem} from '../list-view/ListItem/ListItem'
import {ListItemDescription} from '../list-view/ListItem/Description'
import {ListItemLeadingContent} from '../list-view/ListItem/LeadingContent'
import {ListItemMainContent} from '../list-view/ListItem/MainContent'
import {IssueItemMetadata} from './IssueItemMetadata'
import styles from './IssueItem.module.css'
import {IssuePullRequestDescription} from './IssuePullRequestDescription'
import {IssuePullRequestStateIcon} from './IssuePullRequestStateIcon'
import {IssuePullRequestTitle} from './IssuePullRequestTitle'
import pullRequestStyles from './PullRequestItem.module.css'
import type {RowData} from './types'

export type MetadataField = 'label' | 'assignee' | 'author' | 'milestone'

export type IssueItemProps = {
  data: RowData
  repositoryOwner: string
  repositoryName: string
  showRepository?: boolean
  showAssignees?: boolean
  showCommentCount?: boolean
  showCommentZeroCount?: boolean
  sortingItemSelected?: string
  isActive?: boolean
  isSelected?: boolean
  onSelect?: (selected: boolean) => void
  onClick?: React.MouseEventHandler<HTMLElement>
  /**
   * Href getter for the metadata badge links
   * @param type - metadata type
   * @param name - name of the metadata
   * @returns URL to the metadata
   */
  getMetadataHref: (type: MetadataField, name: string) => string
}

export const IssueItem = ({
  data,
  repositoryOwner,
  repositoryName,
  showRepository = false,
  showAssignees = true,
  showCommentCount = true,
  showCommentZeroCount,
  sortingItemSelected,
  isActive = false,
  isSelected,
  onSelect,
  onClick,
  getMetadataHref,
}: IssueItemProps) => {
  const title = (
    <IssuePullRequestTitle
      data={data}
      href={data.href}
      onClick={onClick}
      getLabelHref={label => getMetadataHref('label', label)}
    />
  )
  const description = (
    <IssuePullRequestDescription
      data={data}
      repositoryOwner={repositoryOwner}
      repositoryName={repositoryName}
      showRepository={showRepository}
      sortingItemSelected={sortingItemSelected}
      getAuthorHref={(login: string) => getMetadataHref('author', login)}
    />
  )
  const metadata = (
    <IssueItemMetadata
      data={data}
      showAssignees={showAssignees}
      showCommentCount={showCommentCount}
      showCommentZeroCount={showCommentZeroCount}
      getAssigneeHref={login => getMetadataHref('assignee', login)}
    />
  )

  return (
    <ListItem
      key={data.id}
      title={title}
      isSelected={isSelected}
      isActive={isActive}
      onSelect={onSelect}
      metadata={metadata}
      metadataContainerClassName={data.__typename === 'Issue' ? styles.ListItem_0 : pullRequestStyles.ListItem_0}
      role="listitem"
    >
      <ListItemLeadingContent className={data.__typename === 'Issue' ? styles.leadingContent : undefined}>
        <IssuePullRequestStateIcon data={data} />
      </ListItemLeadingContent>
      <ListItemMainContent>
        <ListItemDescription>{description}</ListItemDescription>
      </ListItemMainContent>
    </ListItem>
  )
}
