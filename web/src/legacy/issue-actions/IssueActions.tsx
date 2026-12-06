/*
 * Close / reopen split button of the comment composer. Legacy source: packages/issue-actions/IssueActions.tsx
 * (IssueActions, UpdateStateButton, createUpdateStatusButton, UpdateStateButtonOptions) and constants/labels.ts.
 *
 * Changed: the state change is reported through `onStateChange(state, reason)` instead of running Relay
 * mutations; "Close as duplicate" is not offered (it needs the issue picker and a `duplicate_of` field
 * the REST API does not accept).
 */
import {IssueClosedIcon, IssueReopenedIcon, SkipIcon, TriangleDownIcon} from '@primer/octicons-react'
import {ActionList, ActionMenu, Button, ButtonGroup, IconButton, Tooltip} from '@primer/react'
import {useState} from 'react'

import styles from './IssueActions.module.css'

export const ISSUE_ACTION_LABELS = {
  actionListCompletedDescription: 'Done, closed, fixed, resolved',
  actionListNotPlannedNewDescription: "Won't fix, can't repro, stale",
  closeIssue: 'Close issue',
  closeIssueWithComment: 'Close with comment',
  closeAsCompleted: 'Close as completed',
  closeAsNotPlanned: 'Close as not planned',
  moreOptions: 'More options',
  reOpenIssue: 'Reopen issue',
  updateIssueRoleDescription: 'update issue state options menu',
  missingClosePermission: 'You do not have permission to close this issue',
  missingReopenPermission: 'You do not have permission to reopen this issue',
}

export type IssueState = 'OPEN' | 'CLOSED'
export type IssueClosedStateReason = 'COMPLETED' | 'NOT_PLANNED'
export type CloseButtonState = 'OPEN' | 'CLOSED' | 'NOT_PLANNED'

type IssueActionsProps = {
  state: IssueState
  stateReason?: string | null
  hasComment: boolean
  disabled?: boolean
  buttonSize?: 'small' | 'medium'
  viewerCanClose?: boolean
  viewerCanReopen?: boolean
  onStateChange: (state: 'open' | 'closed', reason: 'completed' | 'not_planned' | 'reopened') => void
}

const defaultButtonState = (state: IssueState, stateReason?: string | null): CloseButtonState =>
  state === 'CLOSED' ? (stateReason?.toUpperCase() === 'NOT_PLANNED' ? 'CLOSED' : 'OPEN') : 'CLOSED'

export function IssueActions({
  state,
  stateReason,
  hasComment,
  disabled = false,
  buttonSize = 'medium',
  viewerCanClose = true,
  viewerCanReopen = true,
  onStateChange,
}: IssueActionsProps) {
  const [buttonState, setButtonState] = useState<CloseButtonState>(() => defaultButtonState(state, stateReason))
  const [prevState, setPrevState] = useState(state)
  if (prevState !== state) {
    setPrevState(state)
    setButtonState(defaultButtonState(state, stateReason))
  }
  const viewerCanChange = state === 'OPEN' ? viewerCanClose : viewerCanReopen || viewerCanClose

  return (
    <ButtonGroup className={styles.IssueActionsButtonGroup}>
      <UpdateStateButton
        disabled={disabled}
        issueState={state}
        buttonState={buttonState}
        hasComment={hasComment}
        size={buttonSize}
        viewerCanClose={viewerCanClose}
        viewerCanReopen={viewerCanReopen}
        onClose={reason => onStateChange('closed', reason === 'NOT_PLANNED' ? 'not_planned' : 'completed')}
        onReopen={() => onStateChange('open', 'reopened')}
      />
      <ActionMenu>
        <ActionMenu.Anchor>
          <IconButton icon={TriangleDownIcon} aria-label={ISSUE_ACTION_LABELS.moreOptions} size={buttonSize} disabled={disabled || !viewerCanChange} />
        </ActionMenu.Anchor>
        <ActionMenu.Overlay width="medium">
          <UpdateStateButtonOptions
            buttonState={buttonState}
            setButtonState={setButtonState}
            issueState={state}
            issueStateReason={stateReason?.toUpperCase()}
            viewerCanClose={viewerCanClose}
            viewerCanReopen={viewerCanReopen}
          />
        </ActionMenu.Overlay>
      </ActionMenu>
    </ButtonGroup>
  )
}

type UpdateStatusButtonProps = {
  issueState: IssueState
  buttonState: CloseButtonState
  disabled?: boolean
  onClose: (reason: IssueClosedStateReason) => void
  onReopen: () => void
  hasComment: boolean
  size?: 'small' | 'medium'
  viewerCanReopen?: boolean
  viewerCanClose?: boolean
}

function UpdateStateButton({
  disabled = false,
  issueState,
  buttonState,
  onClose,
  onReopen,
  hasComment,
  size = 'medium',
  viewerCanReopen,
  viewerCanClose,
}: UpdateStatusButtonProps) {
  const reason = getReason(issueState, buttonState)
  const viewerCanPerformAction = issueState === 'CLOSED' && buttonState === 'OPEN' ? viewerCanReopen : viewerCanClose
  const onStateChange = issueState === 'CLOSED' && buttonState === 'OPEN' ? onReopen : () => reason && onClose(reason)
  const Icon = reason === 'COMPLETED' ? IssueClosedIcon : reason === 'NOT_PLANNED' ? SkipIcon : IssueReopenedIcon
  const colorClass = reason === 'COMPLETED' ? styles.colorDone : reason === 'NOT_PLANNED' ? styles.colorMuted : styles.colorOpen

  const button = (
    <Button
      onClick={viewerCanPerformAction && !disabled ? onStateChange : undefined}
      leadingVisual={() => <Icon className={colorClass} />}
      disabled={viewerCanPerformAction && disabled}
      inactive={!viewerCanPerformAction}
      aria-disabled={!viewerCanPerformAction || undefined}
      size={size}
    >
      {getLabelForReason(issueState, hasComment, reason)}
    </Button>
  )

  return viewerCanPerformAction ? (
    button
  ) : (
    <Tooltip text={reason ? ISSUE_ACTION_LABELS.missingClosePermission : ISSUE_ACTION_LABELS.missingReopenPermission} direction="w">
      {button}
    </Tooltip>
  )
}

function getLabelForReason(issueState: IssueState, hasComment: boolean, reason?: IssueClosedStateReason) {
  if (issueState === 'OPEN') {
    if (reason === 'NOT_PLANNED') return ISSUE_ACTION_LABELS.closeAsNotPlanned
    return hasComment ? ISSUE_ACTION_LABELS.closeIssueWithComment : ISSUE_ACTION_LABELS.closeIssue
  }
  if (reason === 'NOT_PLANNED') return ISSUE_ACTION_LABELS.closeAsNotPlanned
  if (reason === undefined) return ISSUE_ACTION_LABELS.reOpenIssue
  return ISSUE_ACTION_LABELS.closeAsCompleted
}

function getReason(issueState: IssueState, buttonState: CloseButtonState): IssueClosedStateReason | undefined {
  if (buttonState === 'NOT_PLANNED') return 'NOT_PLANNED'
  if (issueState === 'OPEN') return 'COMPLETED'
  if (buttonState === 'CLOSED') return 'COMPLETED'
  return undefined
}

function UpdateStateButtonOptions({
  buttonState,
  setButtonState,
  issueState,
  issueStateReason,
  viewerCanClose,
  viewerCanReopen,
}: {
  buttonState: CloseButtonState
  setButtonState: (s: CloseButtonState) => void
  issueState: IssueState
  issueStateReason?: string
  viewerCanClose?: boolean
  viewerCanReopen?: boolean
}) {
  return (
    <ActionList
      showDividers
      selectionVariant="single"
      aria-roledescription={ISSUE_ACTION_LABELS.updateIssueRoleDescription}
      className={styles.issueStateOptionsMenu}
    >
      {issueState === 'CLOSED' && (
        <ActionList.Item onSelect={() => setButtonState('OPEN')} selected={buttonState === 'OPEN'} disabled={!viewerCanReopen}>
          <ActionList.LeadingVisual className={styles.reopenIssueIcon}>
            <IssueReopenedIcon />
          </ActionList.LeadingVisual>
          {ISSUE_ACTION_LABELS.reOpenIssue}
        </ActionList.Item>
      )}
      {(issueState === 'OPEN' || issueStateReason === 'NOT_PLANNED') && (
        <ActionList.Item onSelect={() => setButtonState('CLOSED')} selected={buttonState === 'CLOSED'} disabled={!viewerCanClose}>
          <ActionList.LeadingVisual className={styles.closeCompletedIssueIcon}>
            <IssueClosedIcon />
          </ActionList.LeadingVisual>
          {ISSUE_ACTION_LABELS.closeAsCompleted}
          <ActionList.Description variant="block">{ISSUE_ACTION_LABELS.actionListCompletedDescription}</ActionList.Description>
        </ActionList.Item>
      )}
      {(issueState === 'OPEN' || issueStateReason !== 'NOT_PLANNED') && viewerCanClose && (
        <ActionList.Item onSelect={() => setButtonState('NOT_PLANNED')} selected={buttonState === 'NOT_PLANNED'}>
          <ActionList.LeadingVisual>
            <SkipIcon />
          </ActionList.LeadingVisual>
          {ISSUE_ACTION_LABELS.closeAsNotPlanned}
          <ActionList.Description variant="block">{ISSUE_ACTION_LABELS.actionListNotPlannedNewDescription}</ActionList.Description>
        </ActionList.Item>
      )}
    </ActionList>
  )
}
