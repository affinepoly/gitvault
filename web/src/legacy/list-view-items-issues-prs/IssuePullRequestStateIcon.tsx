// Legacy source: packages/list-view-items-issues-prs/components/IssuePullRequestStateIcon.tsx.
// Changed: reads RowData instead of the Relay fragments; merge queue and archived state are not modelled.
import {ListItemLeadingVisual} from '../list-view/ListItem/LeadingVisual'

import {getIssueStateIcon, getPullRequestEntityState, getPullRequestStateIcon} from './stateIcon'
import type {RowData} from './types'

type IssuePullRequestStateIconProps = {
  data: Pick<RowData, '__typename' | 'state' | 'stateReason' | 'isDraft'>
}

export function IssuePullRequestStateIcon({data}: IssuePullRequestStateIconProps) {
  let {icon, color, description} = getIssueStateIcon(null)

  if (data.__typename === 'PullRequest') {
    const state = getPullRequestEntityState(false, data.isDraft, false, data.state)
    const stateData = getPullRequestStateIcon(state)
    icon = stateData.icon
    color = stateData.color
    description = stateData.description
  }

  if (data.__typename === 'Issue') {
    const stateOrReason =
      data.state === 'CLOSED' && (data.stateReason === 'NOT_PLANNED' || data.stateReason === 'DUPLICATE')
        ? data.stateReason
        : data.state

    const state = getIssueStateIcon(stateOrReason)
    icon = state.icon
    color = state.color
    description = state.description
  }

  return <ListItemLeadingVisual icon={icon} color={color} description={description} data-testid="list-row-state-icon" />
}
