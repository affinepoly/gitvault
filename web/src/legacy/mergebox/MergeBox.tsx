/*
 * Merge box under the pull request timeline. Legacy sources (packages/mergebox):
 * components/MergeBox.tsx (mergeability icon + bordered section stack, border colour from
 * helpers/merge-box-status-presentation.ts), MergeabilityIcon.tsx,
 * sections/common/MergeBoxSectionHeader.tsx, sections/ReviewerSection.tsx (headings and
 * accessible-review-summary.ts), sections/conflicts/conflicts-section-presentation.tsx,
 * sections/DraftStateSection.tsx, sections/merge-section/DirectMergeActionsSection.tsx
 * (merge button with method dropdown: "Create a merge commit", "Squash and merge",
 * "Rebase and merge"), ConfirmMerge.tsx (commit title/message, Confirm/Cancel) and
 * ClosedOrMergedStateMergeBox.tsx.
 *
 * Changed: plain props instead of the mergebox page data and status calculator; the
 * consolidated state is derived from REST `mergeable_state` and the reviews. Checks, merge
 * queue, auto-merge, stacks, bypass toggles, codespaces, head branch deletion and the
 * command line instructions are not ported; the reviewer list is not expandable.
 */
import {
  AlertIcon,
  CheckIcon,
  CodeReviewIcon,
  FileDiffIcon,
  GitMergeIcon,
  GitPullRequestClosedIcon,
  GitPullRequestDraftIcon,
  TriangleDownIcon,
  XIcon,
  type Icon,
} from '@primer/octicons-react'
import {ActionList, ActionMenu, BranchName, Button, ButtonGroup, Flash, FormControl, Heading, IconButton, Textarea, TextInput} from '@primer/react'
import {clsx} from 'clsx'
import {useId, useState, type ReactNode} from 'react'

import confirmStyles from './ConfirmMerge.module.css'
import styles from './MergeBox.module.css'
import iconStyles from './MergeabilityIcon.module.css'
import headerStyles from './MergeBoxSectionHeader.module.css'
import circleStyles from './CircleOcticon.module.css'
import {accessibleReviewSummary, consolidatedReviewState, type ConsolidatedReviewState, type MergeBoxReview} from './review-state'

export type {MergeBoxReview} from './review-state'

export type MergeMethod = 'merge' | 'squash' | 'rebase'

export type MergeBoxProps = {
  state: 'OPEN' | 'CLOSED' | 'MERGED'
  isDraft: boolean
  /** REST `mergeable_state`. */
  mergeableState: string
  mergeable: boolean | null
  headRefName: string
  baseRefName: string
  title: string
  number: number
  commitMessages: string[]
  /** Latest APPROVED / CHANGES_REQUESTED review per reviewer. */
  latestOpinionatedReviews: MergeBoxReview[]
  pendingReviewRequests: string[]
  viewerCanMerge: boolean
  onMerge: (method: MergeMethod, commitTitle: string, commitMessage: string) => Promise<void>
}

const HEADER_ICON_SIZE = 32

function CircleOcticon({icon: IconComponent, className}: {icon: Icon; className?: string}) {
  return (
    <span className={clsx(circleStyles.circle, className)} style={{width: HEADER_ICON_SIZE, height: HEADER_ICON_SIZE}}>
      <IconComponent size={16} />
    </span>
  )
}

export function MergeBoxSectionHeader({
  title,
  subtitle,
  headerId,
  icon,
  children,
  rightSideContent,
}: {
  title: ReactNode
  subtitle?: ReactNode
  headerId?: string
  icon?: ReactNode
  children?: ReactNode
  rightSideContent?: ReactNode
}) {
  return (
    <div className={clsx(headerStyles.wrapper, headerStyles.wrapperLayout)}>
      <div className="d-flex width-full">
        {icon && <div className="mr-2 flex-shrink-0">{icon}</div>}
        <div className={headerStyles.contentLayout}>
          <div className="flex-1">
            <Heading as="h3" id={headerId} className={headerStyles.MergeBoxSectionHeading}>
              {title}
            </Heading>
            <p className="fgColor-muted mb-0 ">{subtitle}</p>
            {children}
          </div>
          {rightSideContent}
        </div>
      </div>
    </div>
  )
}

function ReviewerSection({state, reviews, pending}: {state: ConsolidatedReviewState; reviews: MergeBoxReview[]; pending: string[]}) {
  const id = useId()
  const writeAccess = `${accessibleReviewSummary(reviews)} by reviewers with write access.`
  const sections: Record<ConsolidatedReviewState, {heading: string; subtitle: string; icon: ReactNode}> = {
    APPROVED: {heading: 'Changes approved', subtitle: writeAccess, icon: <CircleOcticon icon={CheckIcon} className="bgColor-success-emphasis fgColor-onEmphasis" />},
    CHANGES_REQUESTED: {heading: 'Changes requested', subtitle: writeAccess, icon: <CircleOcticon icon={FileDiffIcon} className="bgColor-danger-emphasis fgColor-onEmphasis" />},
    REVIEW_REQUIRED: {
      heading: 'Review required',
      subtitle: 'At least 1 approving review is required by reviewers with write access.',
      icon: <CircleOcticon icon={XIcon} className="bgColor-danger-emphasis fgColor-onEmphasis" />,
    },
    REVIEWED: {heading: 'Changes reviewed', subtitle: writeAccess, icon: <CircleOcticon icon={CodeReviewIcon} className="bgColor-neutral-emphasis fgColor-onEmphasis" />},
    REVIEW_REQUESTED: {
      heading: 'Review requested',
      subtitle: 'Review has been requested on this pull request. It is not required to merge.',
      icon: <CircleOcticon icon={CheckIcon} className="bgColor-success-emphasis fgColor-onEmphasis" />,
    },
  }
  const s = sections[state]
  return (
    <section aria-labelledby={id} className="border-bottom color-border-subtle">
      <MergeBoxSectionHeader headerId={id} title={s.heading} subtitle={s.subtitle} icon={s.icon}>
        {reviews.length + pending.length > 0 && (
          <ul className="list-style-none mt-2 f6">
            {reviews.map((r) => (
              <li key={r.login} className="d-flex flex-items-center py-1" style={{gap: 'var(--base-size-4)'}}>
                {r.state === 'APPROVED' ? <CheckIcon className="fgColor-success" /> : <FileDiffIcon className="fgColor-danger" />}
                <strong>{r.login}</strong>
                <span className="fgColor-muted">{r.state === 'APPROVED' ? 'approved these changes' : 'requested changes'}</span>
              </li>
            ))}
            {pending.map((login) => (
              <li key={login} className="d-flex flex-items-center py-1" style={{gap: 'var(--base-size-4)'}}>
                <span className={circleStyles.pendingDot} aria-hidden="true" />
                <strong>{login}</strong>
                <span className="fgColor-muted">Awaiting requested review</span>
              </li>
            ))}
          </ul>
        )}
      </MergeBoxSectionHeader>
    </section>
  )
}

function ConflictsSection({mergeableState, baseRefName}: {mergeableState: string; baseRefName: string}) {
  const id = useId()
  if (mergeableState === 'dirty') {
    return (
      <section aria-labelledby={id} className="border-bottom color-border-subtle">
        <MergeBoxSectionHeader
          headerId={id}
          title="This branch has conflicts that must be resolved"
          subtitle={
            <>
              Use the command line to resolve conflicts before continuing. Conflicting with <BranchName as="span">{baseRefName}</BranchName>.
            </>
          }
          icon={<CircleOcticon icon={AlertIcon} className="bgColor-neutral-emphasis fgColor-onEmphasis" />}
        />
      </section>
    )
  }
  if (mergeableState === 'unknown') {
    return (
      <section aria-labelledby={id} className="border-bottom color-border-subtle">
        <MergeBoxSectionHeader headerId={id} title="Checking for the ability to merge automatically…" subtitle="Hang in there while we check the branch's status." icon={<CircleOcticon icon={AlertIcon} className="bgColor-attention-emphasis fgColor-onEmphasis" />} />
      </section>
    )
  }
  return (
    <section aria-labelledby={id} className="border-bottom color-border-subtle">
      <MergeBoxSectionHeader
        headerId={id}
        title={mergeableState === 'behind' ? 'This branch is out-of-date with the base branch' : 'No conflicts with base branch'}
        subtitle={mergeableState === 'behind' ? 'Merge the latest changes from the base branch into this branch.' : 'Merging can be performed automatically.'}
        icon={<CircleOcticon icon={mergeableState === 'behind' ? AlertIcon : CheckIcon} className={mergeableState === 'behind' ? 'bgColor-attention-emphasis fgColor-onEmphasis' : 'bgColor-success-emphasis fgColor-onEmphasis'} />}
      />
    </section>
  )
}

function DraftStateSection() {
  const id = useId()
  return (
    <section aria-label="Draft state" aria-describedby={id} className="border-bottom color-border-subtle">
      <MergeBoxSectionHeader
        headerId={id}
        title="This pull request is still a work in progress"
        subtitle="Draft pull requests cannot be merged."
        icon={<CircleOcticon icon={GitPullRequestDraftIcon} className={circleStyles.draft} />}
      />
    </section>
  )
}

const METHODS: Record<MergeMethod, {primaryText: string; description: string; button: string; confirm: string}> = {
  merge: {
    primaryText: 'Create a merge commit',
    description: 'All commits from this branch will be added to the base branch via a merge commit.',
    button: 'Merge pull request',
    confirm: 'Confirm merge',
  },
  squash: {
    primaryText: 'Squash and merge',
    description: 'The 1 commit from this branch will be added to the base branch.',
    button: 'Squash and merge',
    confirm: 'Confirm squash and merge',
  },
  rebase: {
    primaryText: 'Rebase and merge',
    description: 'The commits from this branch will be rebased and added to the base branch.',
    button: 'Rebase and merge',
    confirm: 'Confirm rebase and merge',
  },
}

function defaultCommitText(method: MergeMethod, p: Pick<MergeBoxProps, 'title' | 'number' | 'headRefName' | 'commitMessages'>) {
  if (method === 'squash') return {title: `${p.title} (#${p.number})`, message: p.commitMessages.map((m) => `* ${m}`).join('\n')}
  return {title: `Merge pull request #${p.number} from ${p.headRefName}`, message: p.title}
}

function MergeSection(props: MergeBoxProps & {blocked: boolean}) {
  const [method, setMethod] = useState<MergeMethod>('merge')
  const [confirming, setConfirming] = useState(false)
  const [text, setText] = useState(() => defaultCommitText('merge', props))
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<string>()
  const disabled = !props.viewerCanMerge || props.isDraft || props.mergeableState === 'dirty' || props.mergeable === false
  const m = METHODS[method]

  const choose = (next: MergeMethod) => {
    setMethod(next)
    setText(defaultCommitText(next, props))
  }

  const merge = async () => {
    setPending(true)
    setError(undefined)
    try {
      await props.onMerge(method, text.title, text.message)
      setConfirming(false)
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Merge failed')
    } finally {
      setPending(false)
    }
  }

  if (confirming && method !== 'rebase') {
    return (
      <section aria-label="Confirm merge" className="p-3">
        <div className={confirmStyles.ConfirmMergeContainer}>
          <FormControl>
            <FormControl.Label>Commit message</FormControl.Label>
            <TextInput block value={text.title} onChange={(e) => setText((t) => ({...t, title: e.target.value}))} />
          </FormControl>
          <FormControl className="mt-3">
            <FormControl.Label>Extended description</FormControl.Label>
            <Textarea block rows={4} value={text.message} onChange={(e) => setText((t) => ({...t, message: e.target.value}))} />
          </FormControl>
          {error && (
            <Flash variant="danger" className="mt-3">
              {error}
            </Flash>
          )}
          <div className="d-flex gap-2 mt-3">
            <Button variant="primary" onClick={() => void merge()} disabled={pending || !text.title.trim()}>
              {pending ? 'Merging…' : m.confirm}
            </Button>
            <Button onClick={() => setConfirming(false)} disabled={pending}>
              Cancel
            </Button>
          </div>
        </div>
      </section>
    )
  }

  return (
    <section aria-label="Merge" className="p-3">
      <div className="d-flex flex-items-center flex-wrap" style={{gap: 'var(--base-size-8)'}}>
        <ButtonGroup>
          <Button variant={disabled || props.blocked ? 'default' : 'primary'} disabled={disabled || pending} onClick={() => (method === 'rebase' ? void merge() : setConfirming(true))}>
            {m.button}
          </Button>
          <ActionMenu>
            <ActionMenu.Anchor>
              <IconButton icon={TriangleDownIcon} aria-label="Select merge method" variant={disabled || props.blocked ? 'default' : 'primary'} disabled={disabled || pending} />
            </ActionMenu.Anchor>
            <ActionMenu.Overlay width="large">
              <ActionList selectionVariant="single">
                {(Object.keys(METHODS) as MergeMethod[]).map((k) => (
                  <ActionList.Item key={k} selected={method === k} onSelect={() => choose(k)}>
                    {METHODS[k].primaryText}
                    <ActionList.Description variant="block">{k === 'squash' ? `The ${props.commitMessages.length} commit${props.commitMessages.length === 1 ? '' : 's'} from this branch will be combined into one commit in the base branch.` : METHODS[k].description}</ActionList.Description>
                  </ActionList.Item>
                ))}
              </ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
        </ButtonGroup>
        {props.blocked && !disabled && <span className="fgColor-muted f6">Merging is blocked by the branch protection rules; administrators can still merge.</span>}
        {!props.viewerCanMerge && <span className="fgColor-muted f6">Only those with write access to this repository can merge pull requests.</span>}
      </div>
      {error && (
        <Flash variant="danger" className="mt-3">
          {error}
        </Flash>
      )}
    </section>
  )
}

function ClosedOrMergedStateMergeBox({state, headRefName}: {state: 'CLOSED' | 'MERGED'; headRefName: string}) {
  const id = useId()
  return (
    <section aria-labelledby={id}>
      <MergeBoxSectionHeader
        headerId={id}
        title={state === 'MERGED' ? 'Pull request successfully merged and closed' : 'Closed with unmerged commits'}
        subtitle={
          state === 'MERGED' ? (
            <>You&#39;re all set &#8212; the branch has been merged.</>
          ) : (
            <>
              This pull request is closed, but the <BranchName as="span">{headRefName}</BranchName> branch has unmerged commits.
            </>
          )
        }
      />
    </section>
  )
}

/** Legacy merge-box-status-presentation.ts. */
function presentation(rollup: 'ALL_PASSED' | 'MERGED' | 'NEUTRAL') {
  if (rollup === 'ALL_PASSED') return {iconColor: 'var(--bgColor-success-emphasis)', borderColor: 'borderColor-success-emphasis'}
  if (rollup === 'MERGED') return {iconColor: 'var(--bgColor-done-emphasis)', borderColor: 'borderColor-done-emphasis'}
  return {iconColor: 'var(--bgColor-neutral-emphasis)', borderColor: 'borderColor-default'}
}

export function MergeBox(props: MergeBoxProps) {
  const {state, isDraft, mergeableState} = props
  const blocked = mergeableState === 'blocked'
  const review = consolidatedReviewState(props.latestOpinionatedReviews, props.pendingReviewRequests, blocked)
  const readyToMerge = state === 'OPEN' && !isDraft && mergeableState === 'clean' && review !== 'CHANGES_REQUESTED'
  const p = presentation(state === 'MERGED' ? 'MERGED' : readyToMerge ? 'ALL_PASSED' : 'NEUTRAL')
  const icon = state === 'CLOSED' ? GitPullRequestClosedIcon : GitMergeIcon
  const title = state === 'MERGED' ? 'Merged' : state === 'CLOSED' ? 'Closed' : readyToMerge ? 'Ready to merge' : 'Merging is blocked'

  return (
    <div className={clsx(styles.mergePartialContainer, 'position-relative')} data-testid="mergebox-partial">
      <div className="d-none d-lg-block" data-testid="mergeability-icon-wrapper">
        <div
          className={clsx('d-flex flex-justify-center flex-items-center mr-2 rounded-2 height-2 width-2 position-absolute', iconStyles.mergeabilityIcon)}
          style={{backgroundColor: p.iconColor}}
        >
          {(() => {
            const I = icon
            return <I className="fgColor-onEmphasis" size={24} aria-label={title} />
          })()}
        </div>
      </div>
      <div data-testid="mergebox-border-container" className={clsx(state !== 'OPEN' && styles.mergeBoxAdjustBorders, `border rounded-2 ${p.borderColor}`)}>
        {state !== 'OPEN' ? (
          <ClosedOrMergedStateMergeBox state={state} headRefName={props.headRefName} />
        ) : (
          <>
            {review && <ReviewerSection state={review} reviews={props.latestOpinionatedReviews} pending={props.pendingReviewRequests} />}
            {isDraft ? <DraftStateSection /> : <ConflictsSection mergeableState={mergeableState} baseRefName={props.baseRefName} />}
            <MergeSection {...props} blocked={blocked} />
          </>
        )}
      </div>
    </div>
  )
}
