// Legacy source: packages/list-view-items-issues-prs/components/IssuePullRequestDescription.tsx.
// Changed: reads RowData instead of the Relay fragments; ProfileReference renders the login; hovercards,
// Copilot/agent authors and agent suggestions are out of scope.
import {Link, Truncate} from '@primer/react'

import {IssueRelativeTime} from '../ago/Ago'
import {ListItemDescriptionItem} from '../list-view/ListItem/DescriptionItem'
import {useListViewVariant} from '../list-view/ListView/VariantContext'
import styles from './IssueItem.module.css'
import pullRequestDescriptionStyles from './IssuePullRequestDescription.module.css'
import {MilestoneMetadata} from './MilestoneMetadata'
import {CheckRunStatus, ReviewDecision} from './ReviewDecision'
import {VALUES} from './stateIcon'
import type {RowData} from './types'

type DescriptionProps = {
  data: RowData
  repositoryOwner: string
  repositoryName: string
  showRepository?: boolean
  sortingItemSelected?: string
  getAuthorHref?: (login: string) => string
}

export function IssuePullRequestDescription({data, repositoryOwner, repositoryName, ...props}: DescriptionProps) {
  const {number} = data
  const nameWithOwner = `${repositoryOwner}/${repositoryName}`
  const ariaLabels: {[id: string]: string} = {
    number: `number ${number} `,
    repo: `In ${nameWithOwner};`,
  }

  const defaultRepositoryRender = (
    <div className={styles.defaultRepoContainer}>
      <span>{props.showRepository ? nameWithOwner : ''}</span>
      <span className="sr-only">{ariaLabels.number}</span>
    </div>
  )

  const defaultMetaRender = (
    <span className={styles.defaultNumberDescription}>
      <span>#{number}</span>
      &nbsp;
      <span className="sr-only">{ariaLabels.repo}</span>
    </span>
  )

  return (
    <IssuePullRequestDescriptionItem
      data={data}
      defaultRepositoryRender={defaultRepositoryRender}
      defaultMetaRender={defaultMetaRender}
      nameWithOwner={nameWithOwner}
      ariaLabels={ariaLabels}
      {...props}
    />
  )
}

const IssuePullRequestDescriptionItem = ({
  data,
  showRepository = true,
  sortingItemSelected,
  defaultRepositoryRender,
  defaultMetaRender,
  nameWithOwner,
  ariaLabels,
  getAuthorHref,
}: Omit<DescriptionProps, 'repositoryOwner' | 'repositoryName'> & {
  defaultRepositoryRender: React.ReactNode
  defaultMetaRender: React.ReactNode
  nameWithOwner: string
  ariaLabels: {[id: string]: string}
}) => {
  const {variant} = useListViewVariant()
  const {author, state, closedAt, createdAt, updatedAt, stateReason, milestone} = data
  const closed = state !== 'OPEN'

  const authorLogin = author?.login || VALUES.ghostUserLogin
  const authorFullLogin = author?.type === 'Bot' ? `app/${authorLogin}` : authorLogin
  const resourcePath = author?.html_url || `/${authorLogin}`
  return (
    <ListItemDescriptionItem
      data-testid="list-row-repo-name-and-number"
      className={pullRequestDescriptionStyles.descriptionItem}
    >
      {variant === 'compact'
        ? showRepository && (
            <>
              <Truncate title={nameWithOwner} className={pullRequestDescriptionStyles.repositoryNameTruncate}>
                <span className={styles.compactNameWithOwnerLabel}>{nameWithOwner}</span>
              </Truncate>
              <span className="sr-only">{ariaLabels.number}</span>
            </>
          )
        : showRepository && defaultRepositoryRender}
      {defaultMetaRender}
      {variant === 'default' && (
        <>
          {closed ? (
            <TimestampContainer
              displayName={authorLogin}
              authorFullLogin={authorFullLogin}
              resourcePath={resourcePath}
              getAuthorHref={getAuthorHref}
              timestamp={closedAt ?? undefined}
              testId="closed-at"
              action={ActionType.Closed}
            />
          ) : (
            <TimestampContainer
              displayName={authorLogin}
              authorFullLogin={authorFullLogin}
              resourcePath={resourcePath}
              getAuthorHref={getAuthorHref}
              timestamp={createdAt ?? undefined}
              testId="created-at"
              action={ActionType.Opened}
            />
          )}
          {(sortingItemSelected === 'Recently updated' || sortingItemSelected === 'updated') && updatedAt && (
            <div data-testid="updated-at" className={styles.timestampContainer}>
              {' '}
              &middot; Updated{' '}
              <IssueRelativeTime datetime={updatedAt} className={pullRequestDescriptionStyles.RelativeTime} />
            </div>
          )}
        </>
      )}
      {stateReason?.toLowerCase() === 'duplicate' && <span data-testid="state-reason"> &middot;{' Duplicate'}</span>}
      <ReviewDecision decision={data.reviewDecision} variant={variant} />
      {milestone && <MilestoneMetadata title={milestone.title} url={milestone.url} />}
      <CheckRunStatus checks={data.checks} variant={variant} />
    </ListItemDescriptionItem>
  )
}

const ActionType = {
  Opened: 'opened',
  Closed: 'closed',
} as const

type ActionType = (typeof ActionType)[keyof typeof ActionType]

const TimestampContainer = ({
  displayName,
  authorFullLogin,
  resourcePath,
  getAuthorHref,
  timestamp,
  testId,
  action,
}: {
  displayName: string
  authorFullLogin: string
  resourcePath: string
  getAuthorHref?: (resourcePath: string) => string
  timestamp?: string
  testId: string
  action: ActionType
}) => (
  <div data-testid={testId} className={styles.timestampContainer}>
    <span>&middot; </span>
    <span>{action === ActionType.Closed && ' by '}</span>
    <Link href={getAuthorHref ? getAuthorHref(authorFullLogin) : resourcePath} className={styles.authorCreatedLink}>
      {displayName}
    </Link>{' '}
    <span>{action === ActionType.Opened ? ` opened ` : ` was closed `}</span>
    {timestamp && <IssueRelativeTime datetime={timestamp} />}
  </div>
)
