/*
 * Timeline event rows. Legacy sources (packages/timeline-items/components/): LabeledEvent.tsx,
 * UnlabeledEvent.tsx, RolledupLabeledEvent.tsx, Label.tsx, AssignedEvent.tsx, UnassignedEvent.tsx,
 * RolledupAssignedEvent.tsx, AssignmentEventAssignee.tsx, ClosedEvent.tsx, ReopenedEvent.tsx,
 * MilestonedEvent.tsx, DemilestonedEvent.tsx, RenamedTitleEvent.tsx, LockedEvent.tsx,
 * UnlockedEvent.tsx, FallbackEvent.tsx and constants/labels.ts.
 *
 * Changed: the components take the REST `issue_event` data (normalised by the caller) instead of
 * Relay fragments. Dropped: hovercards, intent rationales, closer pull requests/projects (the
 * REST event only carries `commit_id`), deleted-milestone tooltip. Copy and markup are unchanged.
 */
import {
  DotFillIcon,
  IssueReopenedIcon,
  LockIcon,
  MilestoneIcon,
  PencilIcon,
  PersonIcon,
  TagIcon,
  UnlockIcon,
} from '@primer/octicons-react'
import {Link, Tooltip} from '@primer/react'
import {clsx} from 'clsx'
import {Fragment} from 'react'

import {useIssueState, type IssueStateReasonType} from '../issue-pr-state/use-issue-pr-state'
import {RepositoryLabelToken} from '../label-token/RepositoryLabelToken'
import assigneeStyles from './assignees.module.css'
import closedStyles from './ClosedEvent.module.css'
import milestoneStyles from './DemilestonedEvent.module.css'
import labelTooltipStyles from './Label.module.css'
import labelStyles from './labels.module.css'
import renamedStyles from './RenamedTitleEvent.module.css'
import type {EventActorFragment} from './row/EventActor'
import {getLockString} from './utils/get-lock-string'
import {TimelineRow} from './row/TimelineRow'

export const TIMELINE_LABELS = {
  added: 'added',
  removed: 'removed',
  removedTheirAssignment: 'removed their assignment',
  unassigned: 'unassigned',
  locked: 'locked',
  limitedToCollaborators: 'and limited conversation to collaborators',
  unlockedConversation: 'unlocked this conversation',
  closedThis: 'closed this',
  as: 'as',
  in: 'in',
  and: 'and',
  reopenedThis: 'reopened this',
  selfAssignedThis: 'self-assigned this',
  assigned: 'assigned',
  addedToMilestone: 'added this to the',
  removedFromMilestone: 'removed this from the',
  milestone: 'milestone',
  renamedTitle: 'changed the title',
}

/** Props every event row shares. */
export type EventRowProps = {
  actor: EventActorFragment | null
  createdAt: string
  deepLinkUrl: string
  highlighted?: boolean
}

export type TimelineLabel = {
  id?: string | number
  name: string
  color: string
  description?: string | null
}

export function Label({label, href}: {label: TimelineLabel; href: string}): React.ReactElement {
  const {name, description} = label
  const id = `label-${label.id ?? name.replace(/\W+/g, '-')}`
  return (
    <Tooltip
      text={description ?? ''}
      className={clsx(labelTooltipStyles.labelDescriptionTooltip, !description && labelTooltipStyles.hiddenTooltip)}
    >
      <Link href={href} className={labelStyles.labelLink} aria-describedby={`${id}-tooltip`} muted>
        <RepositoryLabelToken
          label={label}
          style={{
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            maxWidth: '20ch',
            cursor: 'pointer',
          }}
        />
        <span className="sr-only" id={`${id}-tooltip`}>
          {description ?? ''}
        </span>
      </Link>
    </Tooltip>
  )
}

type LabelsRenderingProps = {labels: TimelineLabel[]; labelHref: (name: string) => string}

const LabelsRendering = ({labels, labelHref, verb}: LabelsRenderingProps & {verb: string}) => {
  if (labels.length === 0) return null
  return (
    <>
      {`${verb} `}
      {labels.map((label, index) => (
               <Fragment key={index}>
          <div className={labelStyles.labelContainer}>
            <Label label={label} href={labelHref(label.name)} />
          </div>{' '}
        </Fragment>
      ))}
    </>
  )
}

/** `labeled` / `unlabeled`, rolled up: "added A B and removed C". */
export function LabeledEvent({
  added,
  removed,
  labelHref,
  ...row
}: EventRowProps & {added: TimelineLabel[]; removed: TimelineLabel[]; labelHref: (name: string) => string}) {
  return (
    <TimelineRow highlighted={!!row.highlighted} actor={row.actor} createdAt={row.createdAt} deepLinkUrl={row.deepLinkUrl} leadingIcon={TagIcon}>
      <TimelineRow.Main>
        <LabelsRendering labels={added} labelHref={labelHref} verb={TIMELINE_LABELS.added} />
        {added.length > 0 && removed.length > 0 && `${TIMELINE_LABELS.and} `}
        <LabelsRendering labels={removed} labelHref={labelHref} verb={TIMELINE_LABELS.removed} />
      </TimelineRow.Main>
    </TimelineRow>
  )
}

export function AssignmentEventAssignee({assignee}: {assignee: EventActorFragment | null}): React.ReactElement {
  return (
    <Link href={assignee?.profileResourcePath} className={assigneeStyles.assigneeLink} inline>
      {assignee?.login || 'ghost'}
    </Link>
  )
}

const AssigneesRendering = ({
  assignees,
  actorLogin,
  rollup,
  added,
}: {
  assignees: Array<EventActorFragment | null>
  actorLogin: string | undefined
  rollup: boolean
  added: boolean
}) => {
  if (assignees.length === 0) return null
  const selfAssigned = !rollup && assignees.length === 1 && assignees[0]?.login === actorLogin
  return (
    <>
      {!selfAssigned && `${added ? TIMELINE_LABELS.assigned : TIMELINE_LABELS.unassigned} `}
      {assignees.map((assignee, index) => {
        const first = index === 0
        const last = index === assignees.length - 1
        return (
          <div key={index} className={assigneeStyles.assigneeEventContainer}>
            {selfAssigned ? (
              <span>{added ? TIMELINE_LABELS.selfAssignedThis : TIMELINE_LABELS.removedTheirAssignment}</span>
            ) : (
              <>
                {!first && !last && <div className={assigneeStyles.assigneeMarginRight}>,</div>}
                {!first && last && <div className={assigneeStyles.assigneeMarginHorizontal}>{TIMELINE_LABELS.and}</div>}
                <AssignmentEventAssignee assignee={assignee} />
              </>
            )}
          </div>
        )
      })}
    </>
  )
}

/** `assigned` / `unassigned`, rolled up: "assigned A and B and unassigned C". */
export function AssignedEvent({
  added,
  removed,
  ...row
}: EventRowProps & {added: Array<EventActorFragment | null>; removed: Array<EventActorFragment | null>}) {
  const rollup = added.length + removed.length > 1
  return (
    <TimelineRow highlighted={!!row.highlighted} actor={row.actor} createdAt={row.createdAt} deepLinkUrl={row.deepLinkUrl} leadingIcon={PersonIcon}>
      <TimelineRow.Main>
        <AssigneesRendering assignees={added} actorLogin={row.actor?.login} rollup={rollup} added />
        {added.length > 0 && removed.length > 0 && ` ${TIMELINE_LABELS.and} `}
        <AssigneesRendering assignees={removed} actorLogin={row.actor?.login} rollup={rollup} added={false} />
      </TimelineRow.Main>
    </TimelineRow>
  )
}

export function ClosedEvent({
  stateReason,
  stateReasonHref,
  commit,
  showStateReason = true,
  ...row
}: EventRowProps & {
  stateReason: IssueStateReasonType
  stateReasonHref: (query: string) => string
  /** Abbreviated commit id and URL when the issue was closed by a commit. */
  commit?: {abbreviatedOid: string; url: string}
  showStateReason?: boolean
}) {
  const {getStateQuery, issueStateTimelineIcon: icon, issueStateColor} = useIssueState({state: 'CLOSED', stateReason})
  const {stateChangeQuery, stateReasonString} = getStateQuery()

  return (
    <TimelineRow
      highlighted={!!row.highlighted}
      actor={row.actor}
      createdAt={row.createdAt}
      deepLinkUrl={row.deepLinkUrl}
      leadingIcon={icon}
      iconColoring={{backgroundColor: issueStateColor, color: 'var(--fgColor-onEmphasis)'}}
    >
      <TimelineRow.Main>
        {`${TIMELINE_LABELS.closedThis} `}
        {stateReason && stateReason !== 'REOPENED' && showStateReason && (
          <>
            {`${TIMELINE_LABELS.as} `}
            <Link data-testid="state-reason-link" href={stateReasonHref(stateChangeQuery)} inline className={closedStyles.stateReasonLink}>
              {stateReasonString}
            </Link>
          </>
        )}
        {commit && (
          <>
            {`${TIMELINE_LABELS.in} `}
            <Link href={commit.url} data-testid="closer-link" className={closedStyles.closerLink}>
              {commit.abbreviatedOid}
            </Link>
          </>
        )}
      </TimelineRow.Main>
    </TimelineRow>
  )
}

export function ReopenedEvent(row: EventRowProps) {
  return (
    <TimelineRow
      highlighted={!!row.highlighted}
      actor={row.actor}
      createdAt={row.createdAt}
      deepLinkUrl={row.deepLinkUrl}
      iconColoring={{backgroundColor: 'var(--bgColor-open-emphasis)', color: 'var(--fgColor-onEmphasis)'}}
      leadingIcon={IssueReopenedIcon}
    >
      <TimelineRow.Main>
        <span>{TIMELINE_LABELS.reopenedThis} </span>
      </TimelineRow.Main>
    </TimelineRow>
  )
}

function getMilestoneLink(url: string | undefined, title: string): React.ReactElement {
  return (
    <>
      {' '}
      <Link href={url} inline className={milestoneStyles.milestoneLink}>
        {title}
      </Link>{' '}
    </>
  )
}

export function MilestonedEvent({
  title,
  url,
  removed = false,
  ...row
}: EventRowProps & {title: string; url?: string; removed?: boolean}) {
  return (
    <TimelineRow highlighted={!!row.highlighted} actor={row.actor} createdAt={row.createdAt} deepLinkUrl={row.deepLinkUrl} leadingIcon={MilestoneIcon}>
      <TimelineRow.Main>
        {removed ? TIMELINE_LABELS.removedFromMilestone : TIMELINE_LABELS.addedToMilestone}
        {getMilestoneLink(url, title)}
        {TIMELINE_LABELS.milestone}{' '}
      </TimelineRow.Main>
    </TimelineRow>
  )
}

export function RenamedTitleEvent({
  previousTitle,
  currentTitle,
  ...row
}: EventRowProps & {previousTitle: string; currentTitle: string}) {
  return (
    <TimelineRow highlighted={!!row.highlighted} actor={row.actor} createdAt={row.createdAt} deepLinkUrl={row.deepLinkUrl} leadingIcon={PencilIcon}>
      <TimelineRow.Main>
        {TIMELINE_LABELS.renamedTitle}{' '}
        <span className={renamedStyles.defaultColor}>
          <del className={renamedStyles.strikeThrough}>
            <span className="sr-only">[-]</span>
            {previousTitle}
            <span className="sr-only">[/-]</span>
          </del>
        </span>{' '}
        <span className={renamedStyles.defaultColor}>
          <ins className={renamedStyles.noUnderline}>
            <span className="sr-only">[+]</span>
            {currentTitle}
            <span className="sr-only">[/+]</span>
          </ins>
        </span>{' '}
      </TimelineRow.Main>
    </TimelineRow>
  )
}

export function LockedEvent({lockReason, ...row}: EventRowProps & {lockReason: string | null}) {
  const lockReasonString = getLockString(lockReason)
  return (
    <TimelineRow highlighted={!!row.highlighted} actor={row.actor} createdAt={row.createdAt} deepLinkUrl={row.deepLinkUrl} leadingIcon={LockIcon}>
      <TimelineRow.Main>
        {`${TIMELINE_LABELS.locked} `}
        {lockReason && <>{`${TIMELINE_LABELS.as} ${lockReasonString} `}</>}
        {`${TIMELINE_LABELS.limitedToCollaborators} `}
      </TimelineRow.Main>
    </TimelineRow>
  )
}

export function UnlockedEvent(row: EventRowProps) {
  return (
    <TimelineRow highlighted={!!row.highlighted} actor={row.actor} createdAt={row.createdAt} deepLinkUrl={row.deepLinkUrl} leadingIcon={UnlockIcon}>
      <TimelineRow.Main>{`${TIMELINE_LABELS.unlockedConversation} `}</TimelineRow.Main>
    </TimelineRow>
  )
}

/** Any other event: the actor, a plain description and the time (legacy FallbackEvent). */
export function FallbackEvent({text, ...row}: EventRowProps & {text: string}) {
  return (
    <TimelineRow highlighted={!!row.highlighted} actor={row.actor} createdAt={row.createdAt} deepLinkUrl={row.deepLinkUrl} leadingIcon={DotFillIcon}>
      <TimelineRow.Main>{`${text} `}</TimelineRow.Main>
    </TimelineRow>
  )
}

