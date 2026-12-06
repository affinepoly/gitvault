// Ported from legacy packages/repos-branches/components/BranchActionMenu.tsx, read-only entries
// only. Kept: the kebab menu with "Compare" (or "New pull request"), "Activity" and "View rules".
// Dropped (need write APIs): the delete/restore buttons and their dialogs, "Rename branch".
// Changed: `@gitvault-ui/paths` -> app/paths.ts (`activityIndexPath` is built here); toasts do not
// exist in this app, so "View rules" without rulesets is a disabled item explaining why.
import {ActionList, ActionMenu, IconButton} from '@primer/react'

import {GitPullRequestIcon, GitCompareIcon, KebabHorizontalIcon, PulseIcon, ShieldLockIcon} from '@primer/octicons-react'
import {Link} from 'react-router-dom'
import {comparePath, repoTabPath, type RepoLoc} from '../../app/paths'
import type {Branch, PullRequest} from './types'
import {useCurrentUserCanPush, usePullRequestConfig} from './App'

import styles from './BranchActionMenu.module.css'
import {clsx} from 'clsx'

export interface BranchActionMenuProps {
  repo: RepoLoc
  defaultBranch: string
  branch: Pick<Branch, 'name' | 'isDefault' | 'rulesetsPath' | 'path'>
  className?: string
  oid?: string
  pullRequest?: PullRequest
  deletedAt?: string
}

/** Legacy `activityIndexPath({repo, branch})`. */
const activityIndexPath = (repo: RepoLoc, branch: string) =>
  `${repoTabPath(repo, 'activity')}?ref=${encodeURIComponent(branch)}`

/** Legacy `newPullRequestPath({repo, refName})`. */
const newPullRequestPath = (repo: RepoLoc, defaultBranch: string, refName: string) =>
  `${comparePath(repo, defaultBranch, refName)}?expand=1`

export function BranchActionMenu({repo, defaultBranch, branch, className, deletedAt}: BranchActionMenuProps) {
  const {enabled: pullRequestsEnabled, canCreate: canCreatePullRequest} = usePullRequestConfig()
  const currentUserCanPush = useCurrentUserCanPush()
  const canCreatePR = pullRequestsEnabled && canCreatePullRequest && currentUserCanPush

  return (
    <div className={clsx(className, styles.Container)}>
      <div className={styles.ActionButtonGroup}>
        <ActionMenu>
          <ActionMenu.Anchor>
            <IconButton
              icon={KebabHorizontalIcon}
              size="small"
              variant="invisible"
              className="color-fg-muted align-center"
              aria-label="Branch menu"
              name="Branch menu"
            />
          </ActionMenu.Anchor>

          <ActionMenu.Overlay>
            <ActionList>
              {!branch.isDefault && !deletedAt ? (
                <ActionList.LinkItem
                  as={Link}
                  aria-label={canCreatePR ? 'New pull request' : 'Compare'}
                  to={
                    canCreatePR
                      ? newPullRequestPath(repo, defaultBranch, branch.name)
                      : comparePath(repo, defaultBranch, branch.name)
                  }
                  className="text-decoration-skip"
                >
                  <ActionList.LeadingVisual>
                    {canCreatePR ? <GitPullRequestIcon size={16} /> : <GitCompareIcon size={16} />}
                  </ActionList.LeadingVisual>
                  {canCreatePR ? 'New pull request' : 'Compare'}
                </ActionList.LinkItem>
              ) : null}

              <ActionList.LinkItem
                as={Link}
                aria-label={`Activity`}
                to={activityIndexPath(repo, branch.name)}
                className="text-decoration-skip"
              >
                <ActionList.LeadingVisual>
                  <PulseIcon size={16} />
                </ActionList.LeadingVisual>
                Activity
              </ActionList.LinkItem>
              {branch.rulesetsPath ? (
                <ActionList.LinkItem
                  as={Link}
                  aria-label={`View rules`}
                  to={branch.rulesetsPath}
                  className="text-decoration-skip"
                >
                  <ActionList.LeadingVisual>
                    <ShieldLockIcon size={16} />
                  </ActionList.LeadingVisual>
                  View rules
                </ActionList.LinkItem>
              ) : (
                <ActionList.Item disabled>
                  <ActionList.LeadingVisual>
                    <ShieldLockIcon size={16} />
                  </ActionList.LeadingVisual>
                  View rules
                  <ActionList.Description variant="block">
                    There are no rulesets associated with this branch.
                  </ActionList.Description>
                </ActionList.Item>
              )}
            </ActionList>
          </ActionMenu.Overlay>
        </ActionMenu>
      </div>
    </div>
  )
}
