// Legacy sources: packages/list-view-items-issues-prs/constants/stateIcon.ts and constants/values.ts
// (ICONS_VALUES and VALUES merged into this file; unchanged otherwise).
import {
  ArchiveIcon,
  GitMergeIcon,
  GitMergeQueueIcon,
  GitPullRequestClosedIcon,
  GitPullRequestDraftIcon,
  GitPullRequestIcon,
  IssueClosedIcon,
  IssueOpenedIcon,
  SkipIcon,
} from '@primer/octicons-react'

export const VALUES = {
  ghostUserLogin: 'ghost',
}

export const ICONS_VALUES = {
  issueIcons: {
    OPEN: {color: 'var(--fgColor-open)', icon: IssueOpenedIcon, description: 'Status: Open.'},
    CLOSED: {color: 'var(--fgColor-done)', icon: IssueClosedIcon, description: 'Status: Closed (completed).'},
    // same as Closed
    COMPLETED: {color: 'var(--fgColor-done)', icon: IssueClosedIcon, description: 'Status: Closed (completed).'},
    NOT_PLANNED: {color: 'var(--fgColor-muted)', icon: SkipIcon, description: 'Status: Not planned (skipped).'},
    DUPLICATE: {color: 'var(--fgColor-muted)', icon: SkipIcon, description: 'Status: Duplicate of an existing item.'},
  },
  pullRequestIcons: {
    MERGED: {color: 'var(--fgColor-done)', icon: GitMergeIcon, description: 'Status: Merged (completed).'},
    IN_MERGE_QUEUE: {color: 'var(--fgColor-attention)', icon: GitMergeQueueIcon, description: 'Status: In merge queue.'},
    OPEN: {color: 'var(--fgColor-open)', icon: GitPullRequestIcon, description: 'Status: Open (in progress).'},
    CLOSED: {color: 'var(--fgColor-closed)', icon: GitPullRequestClosedIcon, description: 'Status: Closed (abandoned).'},
    DRAFT: {color: 'var(--fgColor-draft)', icon: GitPullRequestDraftIcon, description: 'Status: Draft (not ready).'},
    ARCHIVED: {color: 'var(--fgColor-muted)', icon: ArchiveIcon, description: 'Status: Archived (abandoned).'},
  },
}

export function getIssueStateIcon(stateOrReason: string | null) {
  let issueState = {
    color: 'var(--fgColor-muted)',
    icon: SkipIcon,
    description: ICONS_VALUES.issueIcons.NOT_PLANNED.description,
  }
  if (stateOrReason) {
    const stateKey = `${stateOrReason}` as keyof typeof ICONS_VALUES.issueIcons
    if (stateKey in ICONS_VALUES.issueIcons) {
      issueState = ICONS_VALUES.issueIcons[stateKey]
    } else if (stateOrReason !== 'COMPLETED') {
      throw new Error('Invalid state reason')
    }
  }
  return issueState
}

export type PullRequestStateIconKey = keyof typeof ICONS_VALUES.pullRequestIcons

export function getPullRequestStateIcon(state: string | null) {
  if (!state) {
    return {color: 'var(--fgColor-muted)', icon: SkipIcon, description: ICONS_VALUES.pullRequestIcons.DRAFT.description}
  }
  const stateKey = `${state}` as keyof typeof ICONS_VALUES.pullRequestIcons
  if (stateKey in ICONS_VALUES.pullRequestIcons) {
    return ICONS_VALUES.pullRequestIcons[stateKey]
  }
  throw new Error('Invalid state reason')
}

export function getPullRequestEntityState(
  isArchived: boolean,
  isDraft: boolean,
  isInMergeQueue: boolean,
  state: string,
): PullRequestStateIconKey {
  if (isInMergeQueue) return 'IN_MERGE_QUEUE'
  if (isArchived) return 'ARCHIVED'
  if (isDraft && state === 'OPEN') return 'DRAFT'
  if (Object.hasOwn(ICONS_VALUES.pullRequestIcons, state)) {
    return state as PullRequestStateIconKey
  }
  throw new Error(`Invalid pull request state: ${state}`)
}
