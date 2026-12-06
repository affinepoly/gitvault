// Legacy source: packages/memex/src/client/components/item-state.tsx (issueStateProps, issueStateReasonProps,
// pullRequestStateProps, ItemStateForTitle). Changed: the state comes from `itemState()` (src/api/projects.ts)
// over the REST item; the blocked-issue overlay and merge-queue state are dropped (not in the REST data);
// draft issues use IssueDraftIcon as in board/card/header.tsx.
import {
  GitMergeIcon,
  GitPullRequestClosedIcon,
  GitPullRequestDraftIcon,
  GitPullRequestIcon,
  type Icon,
  IssueClosedIcon,
  IssueDraftIcon,
  IssueOpenedIcon,
  LockIcon,
  SkipIcon,
} from '@primer/octicons-react'

import {itemState, type ProjectItem} from '../../../api/projects'

interface IconProps {
  'aria-label': string
  icon: Icon
  color: string
}

const STATE_PROPS: Record<ReturnType<typeof itemState>, IconProps> = {
  'issue-open': {'aria-label': 'Open issue', icon: IssueOpenedIcon, color: 'var(--fgColor-open)'},
  'issue-completed': {'aria-label': 'Closed as completed issue', icon: IssueClosedIcon, color: 'var(--fgColor-done)'},
  'issue-not-planned': {'aria-label': 'Closed as not planned issue', icon: SkipIcon, color: 'var(--fgColor-muted)'},
  redacted: {'aria-label': 'Redacted issue', icon: LockIcon, color: 'var(--fgColor-muted)'},
  'pr-open': {'aria-label': 'Open pull request', icon: GitPullRequestIcon, color: 'var(--fgColor-open)'},
  'pr-closed': {'aria-label': 'Closed pull request', icon: GitPullRequestClosedIcon, color: 'var(--fgColor-closed)'},
  'pr-merged': {'aria-label': 'Merged pull request', icon: GitMergeIcon, color: 'var(--fgColor-done)'},
  'pr-draft': {'aria-label': 'Draft pull request', icon: GitPullRequestDraftIcon, color: 'var(--fgColor-draft)'},
  draft: {'aria-label': 'Draft issue', icon: IssueDraftIcon, color: 'var(--fgColor-draft)'},
}

export function ItemStateForTitle({item, size = 16, className}: {item: ProjectItem; size?: number; className?: string}) {
  const {icon: IconC, color, ...rest} = STATE_PROPS[itemState(item)]
  // Octicons fill with currentColor; the legacy icons set `color`, so wrap them in a coloured span.
  return (
    <span className="d-inline-flex" style={{color}}>
      <IconC size={size} {...rest} className={className} />
    </span>
  )
}
