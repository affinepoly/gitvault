/*
 * Pull request page header. Legacy sources (packages/pull-requests/components):
 * PullRequestHeader.tsx (classic header: PageHeader with title, number and edit button,
 * state label + summary, TabNav navigation), PullRequestStateLabel.tsx,
 * PullRequestHeaderSummary.tsx (`getSummaryMessageText`), PullRequestHeaderBranches.tsx
 * (classic "into base from head" layout), PullRequestBranchName.tsx,
 * PullRequestHeaderTabNav.tsx and PullRequestHeaderNavigation.tsx / header-tabs.ts
 * (Conversation, Commits, Checks, Files changed with counters).
 *
 * Changed: plain props instead of route query data; title editing inline (legacy
 * PullRequestEditTitleForm) with a Save/Cancel pair; the review menu sits in the Files changed
 * toolbar (review-menu/ReviewMenuButton.tsx, as in legacy PullRequestFilesToolbar); the Code
 * button, merge status button, banners, stacks, change-base selector and processing indicator are
 * not ported. The description row's `gap-2` spacing lives in PullRequestHeaderDescription.module.css.
 */
import {
  ChecklistIcon,
  CommentDiscussionIcon,
  FileDiffIcon,
  GitCommitIcon,
  GitMergeIcon,
  GitPullRequestClosedIcon,
  GitPullRequestDraftIcon,
  GitPullRequestIcon,
  PencilIcon,
  type Icon,
} from '@primer/octicons-react'
import { BranchName, Button, CounterLabel, IconButton, Link, PageHeader, StateLabel, TextInput, Tooltip } from '@primer/react'
import { RelativeTime } from '../../components/RelativeTime'
import {clsx} from 'clsx'
import {useState, type ComponentPropsWithoutRef, type ReactNode} from 'react'
import {Link as RouterLink} from 'react-router-dom'

import branchNameStyles from './PullRequestBranchName.module.css'
import branchesStyles from './PullRequestHeaderBranches.module.css'
import descriptionStyles from './PullRequestHeaderDescription.module.css'
import styles from './PullRequestHeader.module.css'
import navStyles from './PullRequestHeaderNavigation.module.css'
import summaryStyles from './PullRequestHeaderSummary.module.css'
import tabNavStyles from './PullRequestHeaderTabNav.module.css'

export type PullRequestStateType = 'OPEN' | 'CLOSED' | 'MERGED' | 'DRAFT'

const STATE_LABEL_DATA: Record<PullRequestStateType, {status: 'pullOpened' | 'pullClosed' | 'pullMerged' | 'draft'; description: string; icon: Icon}> = {
  OPEN: {status: 'pullOpened', description: 'Open', icon: GitPullRequestIcon},
  CLOSED: {status: 'pullClosed', description: 'Closed', icon: GitPullRequestClosedIcon},
  MERGED: {status: 'pullMerged', description: 'Merged', icon: GitMergeIcon},
  DRAFT: {status: 'draft', description: 'Draft', icon: GitPullRequestDraftIcon},
}

export function PullRequestStateLabel({className, state}: {className?: string; state: PullRequestStateType}) {
  const stateLabel = STATE_LABEL_DATA[state]
  return (
    <StateLabel className={clsx('flex-self-start', className)} status={stateLabel.status}>
      {stateLabel.description}
    </StateLabel>
  )
}

export function PullRequestBranchName({branchText, repositoryOwner, repositoryName, branch, href}: {branchText: string; repositoryName: string; repositoryOwner: string; branch: string; href: string}) {
  return (
    <Tooltip text={`${repositoryOwner}/${repositoryName}:${branch}`}>
      <BranchName as={RouterLink} to={href} className={branchNameStyles.branchName}>
        {branchText}
      </BranchName>
    </Tooltip>
  )
}

function getSummaryMessageText(state: PullRequestStateType, commitsCount: number, actor?: string) {
  const commitsNumberText = `${commitsCount} ${commitsCount > 1 ? 'commits' : 'commit'}`
  if (state === 'MERGED') return actor ? `merged ${commitsNumberText} into` : `${commitsNumberText} merged into`
  return `wants to merge ${commitsNumberText} into`
}

export type PullRequestHeaderData = {
  title: string
  number: number
  state: PullRequestStateType
  author: {login: string; href: string}
  mergedBy?: {login: string; href: string} | null
  mergedTime?: string | null
  commitsCount: number
  baseBranch: string
  headBranch: string
  baseRepositoryOwnerLogin: string
  baseRepositoryName: string
  headRepositoryOwnerLogin: string
  headRepositoryName: string
  viewerCanEditTitle: boolean
}

export type PullRequestTabKey = 'conversation' | 'commits' | 'checks' | 'files'

export type PullRequestHeaderTab = {key: PullRequestTabKey; to: string; count?: number}

const TABS: Record<PullRequestTabKey, {label: string; icon: Icon}> = {
  conversation: {label: 'Conversation', icon: CommentDiscussionIcon},
  commits: {label: 'Commits', icon: GitCommitIcon},
  checks: {label: 'Checks', icon: ChecklistIcon},
  files: {label: 'Files changed', icon: FileDiffIcon},
}

type Props = {
  pullRequest: PullRequestHeaderData
  tabs: PullRequestHeaderTab[]
  activeTab: PullRequestTabKey
  branchHref: (branch: string) => string
  onTitleSave?: (title: string) => Promise<void>
  /** Right side of the tab row (legacy diff stat on Files changed). */
  navigationTrailing?: ReactNode
}

export function PullRequestHeader({pullRequest, tabs, activeTab, branchHref, onTitleSave, navigationTrailing}: Props) {
  const [isEditing, setIsEditing] = useState(false)
  const [draft, setDraft] = useState(pullRequest.title)
  const [saving, setSaving] = useState(false)
  const summaryActor = pullRequest.state === 'MERGED' ? (pullRequest.mergedBy ?? null) : pullRequest.author

  const save = async () => {
    if (!onTitleSave || !draft.trim()) return
    setSaving(true)
    try {
      await onTitleSave(draft.trim())
      setIsEditing(false)
    } finally {
      setSaving(false)
    }
  }

  return (
    <>
      {isEditing && (
        <form
          className="d-flex flex-items-center gap-2 mt-3"
          aria-label="Edit pull request title"
          onSubmit={(e) => {
            e.preventDefault()
            void save()
          }}
        >
          <TextInput aria-label="Pull request title" value={draft} onChange={(e) => setDraft(e.target.value)} block size="large" autoFocus />
          <Button type="submit" disabled={saving || !draft.trim()}>
            Save
          </Button>
          <Button
            variant="invisible"
            onClick={() => {
              setDraft(pullRequest.title)
              setIsEditing(false)
            }}
          >
            Cancel
          </Button>
        </form>
      )}
      <PageHeader className={clsx('flex-items-center', styles.actionsAboveTitleOnNarrow)}>
        {isEditing ? (
          <h1 className="sr-only">{`${pullRequest.title} - #${pullRequest.number}`}</h1>
        ) : (
          <PageHeader.TitleArea>
            <div className={styles.titleWithAction}>
              <PageHeader.Title as="h1" className={clsx('lh-condensed', styles.inlineTitle)}>
                <span className="f1 text-normal markdown-title">{pullRequest.title}</span>
                <span className="sr-only"> - #{pullRequest.number}</span>
              </PageHeader.Title>
              <span className={styles.titleSuffix}>
                <span aria-hidden="true" className="pl-2 fgColor-muted f1-light lh-condensed">
                  #{pullRequest.number}
                </span>
                {pullRequest.viewerCanEditTitle && onTitleSave && (
                  <IconButton
                    icon={PencilIcon}
                    onClick={() => {
                      setDraft(pullRequest.title)
                      setIsEditing(true)
                    }}
                    size="medium"
                    aria-label="Edit title"
                    variant="invisible"
                    className="ml-1"
                  />
                )}
              </span>
            </div>
          </PageHeader.TitleArea>
        )}
        <PageHeader.Description className="d-flex flex-column flex-items-start">
          <div className={clsx('d-flex width-full flex-items-start flex-column flex-sm-row flex-justify-between', descriptionStyles.descriptionRow)}>
            <div className={clsx('d-flex flex-items-center flex-shrink-0', descriptionStyles.stateGroup)}>
              <PullRequestStateLabel state={pullRequest.state} />
            </div>
            <div className="flex-1 overflow-hidden">
              <div className={clsx('fgColor-muted d-flex flex-items-center overflow-hidden', summaryStyles.summaryContainer)}>
                {summaryActor ? (
                  <>
                    <Link muted inline className="text-bold" href={summaryActor.href}>
                      {summaryActor.login}
                    </Link>{' '}
                  </>
                ) : null}
                {getSummaryMessageText(pullRequest.state, pullRequest.commitsCount, summaryActor?.login)}
                <div className={clsx('d-flex flex-items-center gap-1', branchesStyles.branches)}>
                  <PullRequestBranchName
                    branch={pullRequest.baseBranch}
                    branchText={pullRequest.baseBranch}
                    repositoryName={pullRequest.baseRepositoryName}
                    repositoryOwner={pullRequest.baseRepositoryOwnerLogin}
                    href={branchHref(pullRequest.baseBranch)}
                  />
                  <span>from </span>
                  <PullRequestBranchName
                    branch={pullRequest.headBranch}
                    branchText={pullRequest.headRepositoryOwnerLogin !== pullRequest.baseRepositoryOwnerLogin ? `${pullRequest.headRepositoryOwnerLogin}:${pullRequest.headBranch}` : pullRequest.headBranch}
                    repositoryName={pullRequest.headRepositoryName}
                    repositoryOwner={pullRequest.headRepositoryOwnerLogin}
                    href={branchHref(pullRequest.headBranch)}
                  />
                </div>
                {pullRequest.state === 'MERGED' && pullRequest.mergedTime && <RelativeTime datetime={pullRequest.mergedTime} />}
              </div>
            </div>
          </div>
        </PageHeader.Description>
        <PageHeader.Navigation className="tmp-pt-3">
          {navigationTrailing ? <div className={styles.rightContentWrapper}>{navigationTrailing}</div> : null}
          <TabNav aria-label="Pull request navigation">
            {tabs.map((tab) => {
              const {label, icon: TabIcon} = TABS[tab.key]
              return (
                <TabNav.Link
                  key={tab.key}
                  as={RouterLink}
                  to={tab.to}
                  selected={activeTab === tab.key}
                  className={`position-relative flex-shrink-0 text-normal ${navStyles.overrideLineHeight}`}
                >
                  <TabIcon className="fg-muted mr-2 d-none d-sm-inline-block" />
                  {label}
                  {tab.count !== undefined && <CounterLabel className="ml-2">{tab.count.toLocaleString()}</CounterLabel>}
                </TabNav.Link>
              )
            })}
          </TabNav>
        </PageHeader.Navigation>
      </PageHeader>
    </>
  )
}

/** Legacy PullRequestHeaderTabNav.tsx (unchanged apart from the router link typing). */
function TabNavRoot({children, className, ...rest}: ComponentPropsWithoutRef<'nav'> & {'aria-label': string}) {
  return (
    <nav className={clsx(tabNavStyles.TabNav, className)} {...rest}>
      <div className={tabNavStyles.TabNavList}>{children}</div>
    </nav>
  )
}

function TabNavLink({selected, className, children, to}: {selected?: boolean; className?: string; children?: ReactNode; to: string; as?: typeof RouterLink}) {
  return (
    <RouterLink to={to} aria-current={selected ? 'page' : undefined} className={clsx(tabNavStyles.TabNavLink, selected && tabNavStyles.selected, className)}>
      {children}
    </RouterLink>
  )
}

const TabNav = Object.assign(TabNavRoot, {Link: TabNavLink})
