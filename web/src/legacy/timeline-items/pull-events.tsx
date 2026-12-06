/*
 * Pull request timeline rows. The legacy React timeline-items package has no pull request
 * events (the legacy pull request timeline was server rendered), so these follow the
 * TimelineRow conventions of the ported issue events (events.tsx) with the octicons and
 * wording of the legacy pull request timeline: merged, head branch deleted/restored,
 * review requested/removed, reviewed (approved, changes requested, commented, dismissed),
 * committed, ready for review and converted to draft.
 */
import {
  CheckIcon,
  EyeIcon,
  FileDiffIcon,
  GitBranchIcon,
  GitCommitIcon,
  GitMergeIcon,
  GitPullRequestDraftIcon,
  type Icon,
} from '@primer/octicons-react'
import {BranchName, Link} from '@primer/react'

import type {EventActorFragment} from './row/EventActor'
import {TimelineRow} from './row/TimelineRow'
import type {EventRowProps} from './events'

const emphasis = (bg: string) => ({backgroundColor: bg, color: 'var(--fgColor-onEmphasis)'})

export function MergedEvent({
  commit,
  baseRefName,
  ...row
}: EventRowProps & {commit?: {abbreviatedOid: string; url: string}; baseRefName: string}) {
  return (
    <TimelineRow
      highlighted={!!row.highlighted}
      actor={row.actor}
      createdAt={row.createdAt}
      deepLinkUrl={row.deepLinkUrl}
      iconColoring={emphasis('var(--bgColor-done-emphasis)')}
      leadingIcon={GitMergeIcon}
    >
      <TimelineRow.Main>
        merged commit{' '}
        {commit ? (
          <Link href={commit.url} inline className="text-mono">
            {commit.abbreviatedOid}
          </Link>
        ) : null}{' '}
        into <BranchName as="span">{baseRefName}</BranchName>{' '}
      </TimelineRow.Main>
    </TimelineRow>
  )
}

export function HeadRefEvent({restored, headRefName, ...row}: EventRowProps & {restored?: boolean; headRefName: string}) {
  return (
    <TimelineRow
      highlighted={!!row.highlighted}
      actor={row.actor}
      createdAt={row.createdAt}
      deepLinkUrl={row.deepLinkUrl}
      leadingIcon={GitBranchIcon}
    >
      <TimelineRow.Main>
        {restored ? 'restored' : 'deleted'} the <BranchName as="span">{headRefName}</BranchName> branch{' '}
      </TimelineRow.Main>
    </TimelineRow>
  )
}

export function ReviewRequestedEvent({
  removed,
  reviewer,
  ...row
}: EventRowProps & {removed?: boolean; reviewer: EventActorFragment | null}) {
  const self = reviewer && row.actor && reviewer.login === row.actor.login
  return (
    <TimelineRow
      highlighted={!!row.highlighted}
      actor={row.actor}
      createdAt={row.createdAt}
      deepLinkUrl={row.deepLinkUrl}
      leadingIcon={EyeIcon}
    >
      <TimelineRow.Main>
        {removed ? 'removed the request for review from ' : self ? 'self-requested a review' : 'requested a review from '}
        {!self && reviewer ? (
          <Link href={reviewer.profileResourcePath} inline className="text-bold color-fg-default">
            {reviewer.login}
          </Link>
        ) : null}{' '}
      </TimelineRow.Main>
    </TimelineRow>
  )
}

const REVIEW: Record<string, {icon: Icon; coloring?: {backgroundColor: string; color: string}; text: string}> = {
  APPROVED: {icon: CheckIcon, coloring: emphasis('var(--bgColor-success-emphasis)'), text: 'approved these changes'},
  CHANGES_REQUESTED: {icon: FileDiffIcon, coloring: emphasis('var(--bgColor-danger-emphasis)'), text: 'requested changes'},
  COMMENTED: {icon: EyeIcon, text: 'reviewed'},
  DISMISSED: {icon: EyeIcon, text: 'reviewed (dismissed)'},
}

/** The header row of a submitted review; the review body renders below it as a comment. */
export function ReviewedEvent({state, ...row}: EventRowProps & {state: string}) {
  const r = REVIEW[state] ?? REVIEW.COMMENTED!
  return (
    <TimelineRow
      highlighted={!!row.highlighted}
      actor={row.actor}
      createdAt={row.createdAt}
      deepLinkUrl={row.deepLinkUrl}
      leadingIcon={r.icon}
      iconColoring={r.coloring}
    >
      <TimelineRow.Main>{r.text} </TimelineRow.Main>
    </TimelineRow>
  )
}

export function DraftStateEvent({draft, ...row}: EventRowProps & {draft: boolean}) {
  return (
    <TimelineRow
      highlighted={!!row.highlighted}
      actor={row.actor}
      createdAt={row.createdAt}
      deepLinkUrl={row.deepLinkUrl}
      leadingIcon={draft ? GitPullRequestDraftIcon : EyeIcon}
    >
      <TimelineRow.Main>{draft ? 'marked this pull request as draft' : 'marked this pull request as ready for review'} </TimelineRow.Main>
    </TimelineRow>
  )
}

/** Legacy "added N commits" group: one row with the commit list as secondary content. */
export function CommitsEvent({
  commits,
  ...row
}: EventRowProps & {commits: Array<{sha: string; message: string; url: string}>}) {
  return (
    <TimelineRow
      highlighted={!!row.highlighted}
      actor={row.actor}
      createdAt={row.createdAt}
      deepLinkUrl={row.deepLinkUrl}
      leadingIcon={GitCommitIcon}
    >
      <TimelineRow.Main>
        added {commits.length} {commits.length === 1 ? 'commit' : 'commits'}{' '}
      </TimelineRow.Main>
      <TimelineRow.Secondary>
        <ul className="list-style-none mt-1">
          {commits.map((c) => (
            <li key={c.sha} className="d-flex flex-items-center f6 py-1" style={{gap: 'var(--base-size-8)'}}>
              <GitCommitIcon size={12} className="color-fg-muted flex-shrink-0" />
              <Link href={c.url} className="color-fg-default flex-1" style={{minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap'}}>
                {c.message}
              </Link>
              <Link href={c.url} className="text-mono color-fg-muted">
                {c.sha.slice(0, 7)}
              </Link>
            </li>
          ))}
        </ul>
      </TimelineRow.Secondary>
    </TimelineRow>
  )
}
