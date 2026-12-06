// Legacy source: packages/issue-pr-state/use-issue-pr-state.ts and constants.ts.
// Changed: unknown state reasons fall back to empty strings instead of throwing; `sourceIcon` dropped.
import {CheckCircleIcon, CircleSlashIcon} from '@primer/octicons-react'
import type {StateLabelProps} from '@primer/react'
import {useCallback, useMemo} from 'react'

export const IssueStateReason = {
  COMPLETED: 'COMPLETED',
  NOT_PLANNED: 'NOT_PLANNED',
  DUPLICATE: 'DUPLICATE',
  REOPENED: 'REOPENED',
} as const
export type IssueStateReasonType = keyof typeof IssueStateReason | null | undefined
export type IssueStateType = 'OPEN' | 'CLOSED'
export type PullRequestStateType = IssueStateType | 'MERGED' | 'IN_MERGE_QUEUE' | 'DRAFT' | undefined | null

export const IssueStateReasonStrings = {
  COMPLETED: 'completed',
  NOT_PLANNED: 'not planned',
  DUPLICATE: 'duplicate',
  REOPENED: 'reopened',
}

export const IssueStateChangeQuery = {
  COMPLETED: 'is:issue state:closed archived:false reason:completed',
  NOT_PLANNED: 'is:issue state:closed archived:false reason:not-planned',
  DUPLICATE: 'is:issue state:closed archived:false reason:duplicate',
  REOPENED: '',
}

/** REST `state_reason` (`not_planned`) → GraphQL enum (`NOT_PLANNED`). */
export const toStateReasonEnum = (reason: string | null | undefined): IssueStateReasonType => {
  const key = reason?.toUpperCase()
  return key && key in IssueStateReason ? (key as keyof typeof IssueStateReason) : null
}

type StatusType = StateLabelProps['status']

export function useIssueState({
  state,
  stateReason,
  options,
}: {
  state: PullRequestStateType
  stateReason?: IssueStateReasonType
  options?: {longText: boolean}
}) {
  const stateString = useMemo(() => {
    const stateType = `${state}${options?.longText ? ' long' : ''}`
    switch (stateType) {
      case 'OPEN':
      case 'OPEN long':
        return 'Open'
      case 'CLOSED long': {
        const base = 'Closed'
        return stateReason === 'NOT_PLANNED'
          ? `${base} as not planned`
          : stateReason === 'DUPLICATE'
            ? `${base} as duplicate`
            : base
      }
      case 'CLOSED':
        return stateReason === 'NOT_PLANNED' ? `Not planned` : stateReason === 'DUPLICATE' ? `Duplicate` : 'Closed'
      default:
        return ''
    }
  }, [state, options?.longText, stateReason])

  const stateStatus: StatusType = useMemo(() => {
    switch (state) {
      case 'OPEN':
        return 'issueOpened'
      case 'CLOSED':
        return stateReason === 'NOT_PLANNED' || stateReason === 'DUPLICATE' ? 'issueClosedNotPlanned' : 'issueClosed'
      default:
        return 'issueClosed'
    }
  }, [state, stateReason])

  const getStateQuery = useCallback(() => {
    return {
      stateChangeQuery: stateReason ? IssueStateChangeQuery[stateReason] : '',
      stateReasonString: stateReason ? IssueStateReasonStrings[stateReason] : '',
    }
  }, [stateReason])

  const issueStateColor =
    stateReason === IssueStateReason.NOT_PLANNED || stateReason === IssueStateReason.DUPLICATE
      ? 'var(--bgColor-neutral-emphasis)'
      : 'var(--bgColor-done-emphasis)'

  const issueStateTimelineIcon =
    stateReason === IssueStateReason.NOT_PLANNED || stateReason === IssueStateReason.DUPLICATE
      ? CircleSlashIcon
      : CheckCircleIcon

  return {stateString, stateStatus, getStateQuery, issueStateColor, issueStateTimelineIcon}
}
