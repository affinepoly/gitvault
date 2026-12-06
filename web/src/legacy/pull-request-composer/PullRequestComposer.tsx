/*
 * Pull request composer. Legacy sources (packages/pull-request-composer): PullRequestComposer.tsx
 * ("Compare changes" header, base ← compare branch pickers, Title (required), Description,
 * action pills, create button), ComposerBranchName.tsx, ComposerActionPills.tsx with
 * ComposerReviewerPicker / ComposerAssigneePicker / ComposerLabelPicker (pill labels such as
 * "Reviewers", "1 reviewer", "3 labels"), CreatePullRequestButton.tsx (Create pull request /
 * Create draft) and ComposerTabs.tsx (Commits / Changes panels).
 *
 * Changed: plain props and callbacks instead of the Rails form post; the branch pickers are the
 * ported RefSelector (navigating to the new base/head) instead of an icon anchor; the
 * mergeability check button is replaced by the ahead/behind summary of the comparison; the
 * Changes panel shows the diff (legacy showed "Change diffs are coming soon.").
 */
import {ArrowLeftIcon, PersonAddIcon, PersonIcon, TagIcon, TriangleDownIcon, type Icon} from '@primer/octicons-react'
import {ActionList, ActionMenu, AvatarStack, BranchName, Button, ButtonGroup, Flash, Heading, IconButton, SelectPanel, TextInput, type SelectPanelItemInput} from '@primer/react'
import {UnderlinePanels} from '@primer/react/experimental'
import {useRef, useState, type ReactNode} from 'react'

import {CommentBox} from '../comment-box/CommentBox'
import {GitVaultAvatar} from '../gitvault-avatar/GitVaultAvatar'
import pillStyles from './ComposerActionPills.module.css'
import branchStyles from './ComposerBranchName.module.css'
import buttonStyles from './CreatePullRequestButton.module.css'
import styles from './PullRequestComposer.module.css'

export type ComposerUser = {login: string; avatarUrl: string}
export type ComposerLabel = {name: string; color: string; description?: string | null}

export type PullRequestComposerSubmit = {
  title: string
  body: string
  draft: boolean
  reviewers: string[]
  assignees: string[]
  labels: string[]
}

type Props = {
  baseRepositoryOwner: string
  baseRepositoryName: string
  baseBranch: string
  headBranch: string
  /** The ported RefSelector buttons for the base and compare branches. */
  baseSelector: ReactNode
  headSelector: ReactNode
  /** Summary of the comparison (commits ahead, identical branches). */
  comparisonSummary?: ReactNode
  defaultTitle: string
  canSubmit: boolean
  users: ComposerUser[]
  labels: ComposerLabel[]
  onSubmit: (data: PullRequestComposerSubmit) => Promise<void>
  /** Commits and Changes panels; omitted when base and head are the same branch. */
  commitsPanel?: ReactNode
  changesPanel?: ReactNode
  commitCount?: number
  issueHref?: (n: number) => string
  userHref?: (login: string) => string
}

export function ComposerBranchName({branch, branchText, repositoryOwner, repositoryName, button}: {branch: string; branchText: string; repositoryOwner: string; repositoryName: string; button?: ReactNode}) {
  // The ported RefSelector button already shows the branch name; render it in place of the label.
  if (button) return <>{button}</>
  return (
    <span className={branchStyles.branchWithButton}>
      <BranchName as="span" className={branchStyles.branchName} title={`${repositoryOwner}/${repositoryName}:${branch}`}>
        {branchText}
      </BranchName>
      {button}
    </span>
  )
}

/** Shared shape of the reviewer / assignee / label pills (legacy Composer*Picker anchors). */
function PillPicker({
  title,
  items,
  selected,
  onChange,
  emptyLabel,
  emptyIcon,
  countLabel,
  leadingVisual,
}: {
  title: string
  items: SelectPanelItemInput[]
  selected: string[]
  onChange: (ids: string[]) => void
  emptyLabel: string
  emptyIcon: Icon
  countLabel: (n: number) => string
  leadingVisual: ReactNode
}) {
  const [open, setOpen] = useState(false)
  const [filter, setFilter] = useState('')
  const anchorRef = useRef<HTMLButtonElement>(null)
  const shown = items.filter((i) => !filter || String(i.text).toLowerCase().includes(filter.toLowerCase()))
  const selectedItems = items.filter((i) => selected.includes(String(i.id)))
  const hasSelection = selected.length > 0
  return (
    <>
      <Button
        ref={anchorRef}
        type="button"
        size="small"
        onClick={() => setOpen(true)}
        leadingVisual={hasSelection ? () => <>{leadingVisual}</> : emptyIcon}
        className={hasSelection ? undefined : pillStyles.ghostButton}
        aria-haspopup="dialog"
      >
        {hasSelection ? countLabel(selected.length) : emptyLabel}
      </Button>
      <SelectPanel
        title={title}
        open={open}
        onOpenChange={setOpen}
        renderAnchor={null}
        anchorRef={anchorRef}
        items={shown}
        selected={selectedItems}
        onSelectedChange={(next: SelectPanelItemInput[]) => onChange(next.map((i) => String(i.id)))}
        onFilterChange={setFilter}
        filterValue={filter}
      />
    </>
  )
}

export function PullRequestComposer(props: Props) {
  const [title, setTitle] = useState<{value: string; dirty: boolean}>({value: props.defaultTitle, dirty: false})
  const [body, setBody] = useState('')
  const [isDraft, setIsDraft] = useState(false)
  const [reviewers, setReviewers] = useState<string[]>([])
  const [assignees, setAssignees] = useState<string[]>([])
  const [labels, setLabels] = useState<string[]>([])
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<string>()
  const titleValue = title.dirty ? title.value : props.defaultTitle
  const canSubmit = props.canSubmit && titleValue.trim().length > 0 && !submitting
  const sameBranch = props.baseBranch === props.headBranch

  const userItems = (exclude?: string): SelectPanelItemInput[] =>
    props.users
      .filter((u) => u.login !== exclude)
      .map((u) => ({id: u.login, text: u.login, leadingVisual: () => <GitVaultAvatar src={u.avatarUrl} size={20} alt="" />}))
  const avatars = (logins: string[]) => {
    const users = props.users.filter((u) => logins.includes(u.login))
    if (users.length === 1) return <GitVaultAvatar src={users[0]?.avatarUrl ?? ''} size={16} alt="" />
    return (
      <AvatarStack size={16}>
        {users.slice(0, 3).map((u) => (
          <GitVaultAvatar key={u.login} src={u.avatarUrl} size={16} alt="" />
        ))}
      </AvatarStack>
    )
  }

  const submit = async () => {
    if (!canSubmit) return
    setSubmitting(true)
    setError(undefined)
    try {
      await props.onSubmit({title: titleValue.trim(), body, draft: isDraft, reviewers, assignees, labels})
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not create the pull request')
      setSubmitting(false)
    }
  }

  return (
    <div className={styles.page}>
      <form
        data-testid="pull-request-composer"
        className={styles.container}
        onSubmit={(e) => {
          e.preventDefault()
          void submit()
        }}
      >
        <header>
          <Heading as="h3" variant="medium">
            Compare changes
          </Heading>
          <p className="fgColor-muted mt-1">See what&apos;s changed or start a new pull request.</p>
          <hr />
        </header>
        <div className={styles.field}>
          <span className={styles.subHeading}>Choose two branches to compare</span>
          <div className={styles.branches}>
            <span className="sr-only">Base:</span>
            <ComposerBranchName
              branch={props.baseBranch}
              branchText={props.baseBranch}
              repositoryName={props.baseRepositoryName}
              repositoryOwner={props.baseRepositoryOwner}
              button={props.baseSelector}
            />
            <ArrowLeftIcon size={16} className="fgColor-muted" />
            <span className="sr-only">Compare:</span>
            <ComposerBranchName
              branch={props.headBranch}
              branchText={props.headBranch}
              repositoryName={props.baseRepositoryName}
              repositoryOwner={props.baseRepositoryOwner}
              button={props.headSelector}
            />
            {props.comparisonSummary}
          </div>
        </div>

        <div className={styles.field}>
          <label htmlFor="pull-request-title" className={styles.subHeading}>
            Title{' '}
            <span className={styles.required} aria-hidden="true">
              (required)
            </span>
          </label>
          <TextInput
            block
            id="pull-request-title"
            required
            value={titleValue}
            onChange={(event) => setTitle({value: event.target.value, dirty: true})}
            aria-label="Pull request title"
            placeholder="Title"
          />
        </div>

        <div className={styles.field}>
          <span className={styles.subHeading}>Description</span>
          <CommentBox label="Pull request description" value={body} onChange={setBody} placeholder="Add your description here..." issueHref={props.issueHref} userHref={props.userHref} />
        </div>

        <div className={pillStyles.Pills}>
          <PillPicker
            title="Request reviewers"
            items={userItems()}
            selected={reviewers}
            onChange={setReviewers}
            emptyLabel="Reviewers"
            emptyIcon={PersonAddIcon}
            countLabel={(n) => (n === 1 ? '1 reviewer' : `${n} reviewers`)}
            leadingVisual={avatars(reviewers)}
          />
          <PillPicker
            title="Assign up to 10 people"
            items={userItems()}
            selected={assignees}
            onChange={setAssignees}
            emptyLabel="Assignees"
            emptyIcon={PersonIcon}
            countLabel={(n) => (n === 1 ? '1 assignee' : `${n} assignees`)}
            leadingVisual={avatars(assignees)}
          />
          <PillPicker
            title="Apply labels"
            items={props.labels.map((l) => ({
              id: l.name,
              text: l.name,
              description: l.description ?? undefined,
              leadingVisual: () => <span className={pillStyles.labelDot} style={{backgroundColor: `#${l.color}`, display: 'inline-block'}} />,
            }))}
            selected={labels}
            onChange={setLabels}
            emptyLabel="Labels"
            emptyIcon={TagIcon}
            countLabel={(n) => (n === 1 ? '1 label' : `${n} labels`)}
            leadingVisual={
              <span className={pillStyles.labelDots}>
                {props.labels
                  .filter((l) => labels.includes(l.name))
                  .slice(0, 3)
                  .map((l) => (
                    <span key={l.name} className={pillStyles.labelDot} style={{backgroundColor: `#${l.color}`}} />
                  ))}
              </span>
            }
          />
        </div>

        {error && <Flash variant="danger">{error}</Flash>}

        <div className={styles.actions}>
          <ButtonGroup className={buttonStyles.Group}>
            <Button type="submit" variant="primary" disabled={!canSubmit} loading={submitting}>
              {isDraft ? 'Create draft' : 'Create pull request'}
            </Button>
            <ActionMenu>
              <ActionMenu.Anchor>
                <IconButton variant="primary" icon={TriangleDownIcon} aria-label="Choose how to create this pull request" disabled={!canSubmit} />
              </ActionMenu.Anchor>
              <ActionMenu.Overlay align="end">
                <ActionList selectionVariant="single">
                  <ActionList.Item selected={!isDraft} onSelect={() => setIsDraft(false)}>
                    Create pull request
                    <ActionList.Description variant="block">Open a pull request that is ready for review.</ActionList.Description>
                  </ActionList.Item>
                  <ActionList.Item selected={isDraft} onSelect={() => setIsDraft(true)}>
                    Create draft
                    <ActionList.Description variant="block">Cannot be merged until marked ready for review.</ActionList.Description>
                  </ActionList.Item>
                </ActionList>
              </ActionMenu.Overlay>
            </ActionMenu>
          </ButtonGroup>
        </div>
      </form>

      {!sameBranch && (props.commitsPanel || props.changesPanel) && (
        <UnderlinePanels aria-label="Comparison details">
          <UnderlinePanels.Tab counter={props.commitCount}>Commits</UnderlinePanels.Tab>
          <UnderlinePanels.Tab>Changes</UnderlinePanels.Tab>
          <UnderlinePanels.Panel>{props.commitsPanel}</UnderlinePanels.Panel>
          <UnderlinePanels.Panel>{props.changesPanel}</UnderlinePanels.Panel>
        </UnderlinePanels>
      )}
    </div>
  )
}
