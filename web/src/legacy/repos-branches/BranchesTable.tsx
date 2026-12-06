// Ported from legacy packages/repos-branches/components/BranchesTable.tsx (Primer `DataTable`,
// same columns, widths, skeletons and empty state). Changed: components are imported directly
// instead of `lazy()`; the delete/restore overrides are gone with the write actions; the repo
// comes from our RepoContext. The "Check status" column is kept but stays empty (no status-check
// API, legacy `StatusCheckRollup` not ported); the pull request column is hidden because pull
// requests are disabled (no API), exactly as legacy does for repositories without them.
import type {FC, ReactNode} from 'react'
import {Label} from '@primer/react'
import {Blankslate, DataTable, SkeletonBox} from '@primer/react/experimental'

import {GitBranchIcon} from '@primer/octicons-react'
import {useCurrentRepo} from '../../repos/RepoContext'
import type {Branch, BranchMetadata, PullRequest} from './types'
import BranchDescription from './BranchDescription'
import AheadBehindCount, {AheadBehindCountWidth} from './AheadBehindCount'
import {UpdatedBy} from './UpdatedBy'
import {BranchActionMenu} from './BranchActionMenu'
import PullRequestLabel from './PullRequestLabel'
import {usePullRequestConfig} from './App'

import styles from './BranchesTable.module.css'
import {clsx} from 'clsx'

export default function BranchesTable({
  labelId,
  branches,
  deferredMetadata,
  showMergeQueueHeader,
  isLarge = false,
  emptyState,
}: {
  labelId?: string
  branches: Branch[]
  deferredMetadata?: Map<string, BranchMetadata>
  showMergeQueueHeader?: boolean
  isLarge?: boolean
  /** New: replaces the "No branches match the search" description when given. */
  emptyState?: {heading: string; description: string}
}) {
  const {loc, repo} = useCurrentRepo()
  const {enabled: pullRequestsEnabled} = usePullRequestConfig()

  const tableData = branches.map(branch => {
    const metadata = deferredMetadata?.get(branch.name)
    return {
      id: branch.name,
      ...branch,
      author: branch.author ?? metadata?.author,
      oid: metadata?.oid ?? branch.oid,
      aheadBehind: metadata?.aheadBehind,
      statusCheckRollup: metadata?.statusCheckRollup,
      pullRequest: metadata?.pullRequest,
      mergeQueue: metadata?.mergeQueue,
      maxDiverged: metadata?.maxDiverged,
      isLarge,
      deleted: !!branch.deletedAt,
    }
  })

  if (branches.length === 0) {
    return (
      <Blankslate border>
        <Blankslate.Visual>
          <GitBranchIcon size="medium" />
        </Blankslate.Visual>
        <Blankslate.Heading>{emptyState?.heading ?? 'No branches'}</Blankslate.Heading>
        <Blankslate.Description>{emptyState?.description ?? 'No branches match the search'}</Blankslate.Description>
      </Blankslate>
    )
  }

  return (
    <DataTable
      aria-labelledby={labelId}
      data={tableData}
      columns={[
        {
          header: 'Branch',
          field: 'name',
          width: 'grow',
          renderCell: row => <BranchDescription {...row} />,
        },
        {
          header: 'Updated',
          field: 'author',
          width: 180,
          renderCell: ({author, authoredDate, deletedAt}) => {
            return (
              <VerticallyCenteredCell>
                <UpdatedBy user={author} updatedAt={authoredDate} deletedAt={deletedAt} />
              </VerticallyCenteredCell>
            )
          },
        },
        {
          header: 'Check status',
          id: 'statusCheckRollup',
          width: 125,
          renderCell: () => {
            const skeleton = <SkeletonBox width="33%" height="20px" style={{maxWidth: '42px'}} />

            if (!deferredMetadata) {
              return <VerticallyCenteredCell>{skeleton}</VerticallyCenteredCell>
            }
            // No status checks API: legacy renders nothing for branches without a rollup.
            return null
          },
        },
        {
          header: () => (
            <div className={styles.CenteredContent}>
              <span className={styles.BorderedText}>Behind</span>
              <span className={styles.PaddedText}>Ahead</span>
            </div>
          ),
          field: 'aheadBehind',
          width: AheadBehindCountWidth,
          renderCell: ({isDefault, aheadBehind, maxDiverged}) => {
            const skeleton = <SkeletonBox width={`${AheadBehindCountWidth - 24}px`} height="20px" />

            if (!deferredMetadata) {
              return <VerticallyCenteredCell>{skeleton}</VerticallyCenteredCell>
            }

            if (isDefault) {
              return (
                <VerticallyCenteredCell className={styles.VerticallyCenteredCell}>
                  <Label>Default</Label>
                </VerticallyCenteredCell>
              )
            }

            if (aheadBehind) {
              return (
                <AheadBehindCount
                  width={AheadBehindCountWidth - 24}
                  aheadCount={aheadBehind[0]}
                  behindCount={aheadBehind[1]}
                  maxDiverged={maxDiverged}
                />
              )
            }
            return null
          },
        },
        ...(showMergeQueueHeader || pullRequestsEnabled
          ? [
              {
                header: showMergeQueueHeader ? 'Merge queue' : 'Pull request',
                id: 'pullRequestOrMergeQueue',
                width: 125,
                renderCell: ({pullRequest}: {pullRequest?: PullRequest}) => {
                  const skeleton = <SkeletonBox width="33%" height="20px" style={{maxWidth: '75px'}} />

                  if (!deferredMetadata) {
                    return <VerticallyCenteredCell>{skeleton}</VerticallyCenteredCell>
                  }

                  if (pullRequestsEnabled && pullRequest) {
                    return (
                      <VerticallyCenteredCell>
                        <PullRequestLabel pullRequest={pullRequest} />
                      </VerticallyCenteredCell>
                    )
                  }

                  return null
                },
              },
            ]
          : []),
        {
          header: () => <span className={clsx('sr-only', styles.RelativeText)}>Action menu</span>,
          id: 'actionMenu',
          width: 70,
          renderCell: ({isDefault, name, rulesetsPath, path, oid, pullRequest, deletedAt}) => (
            <BranchActionMenu
              repo={loc}
              defaultBranch={repo.default_branch}
              branch={{isDefault, name, rulesetsPath, path}}
              oid={oid}
              pullRequest={pullRequest}
              deletedAt={deletedAt}
              className={styles.BranchActionMenu}
            />
          ),
        },
      ]}
    />
  )
}

const VerticallyCenteredCell: FC<{className?: string; children: ReactNode}> = ({className, children}) => (
  <div className={clsx(styles.VerticallyCenteredCellBase, className)}>{children}</div>
)
