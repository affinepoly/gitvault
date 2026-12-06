/*
 * Issue header. Legacy sources (packages/issue-viewer/components/): ContentWrapper.tsx and
 * header/Header.tsx, HeaderViewer.tsx, HeaderEditor.tsx (+ IssueTitleInput), HeaderMenu.tsx,
 * HeaderMetadata.tsx, HeaderState.tsx, IssueMetadata.tsx, AssigneesMetadata.tsx,
 * MilestoneMetadata.tsx; constants/labels.ts and buttons.ts. CSS modules copied unchanged.
 *
 * Path: the non-sticky header (`issues_sticky_header` off, `useViewportQueries` off), as legacy
 * renders it on the full issue page. Changed: plain props; the title is plain text (no `titleHTML`);
 * no linked PRs / sub-issue / parent / tracked-by pills (no REST data), no sticky mini-header.
 */
import {CopyIcon, MilestoneIcon, PencilIcon} from '@primer/octicons-react'
import {AvatarStack, Button, IconButton, Link, PageHeader, StateLabel, TextInput, Truncate} from '@primer/react'
import {clsx} from 'clsx'
import {useEffect, useRef, useState} from 'react'

import {GitVaultAvatar} from '../../gitvault-avatar/GitVaultAvatar'
import {useIssueState, type IssueStateReasonType, type IssueStateType} from '../../issue-pr-state/use-issue-pr-state'
import {LabelsList, type ListLabel} from '../../issue-metadata/LabelsList'
import contentStyles from '../ContentWrapper.module.css'
import assigneesStyles from './AssigneesMetadata.module.css'
import styles from './Header.module.css'
import editorStyles from './HeaderEditor.module.css'
import menuStyles from './HeaderMenu.module.css'
import metadataStyles from './HeaderMetadata.module.css'
import stateStyles from './HeaderState.module.css'
import viewerStyles from './HeaderViewer.module.css'
import issueMetadataStyles from './IssueMetadata.module.css'
import milestoneStyles from './MilestoneMetadata.module.css'

export function ContentWrapper({children}: {children: React.ReactNode}) {
  return <div className={contentStyles.contentContainer}>{children}</div>
}

export type HeaderData = {
  title: string
  number: number
  url: string
  state: IssueStateType
  stateReason: IssueStateReasonType
  nameWithOwner: string
  viewerCanUpdate: boolean
  assignees: Array<{id: string | number; login: string; avatarUrl: string; profileHref?: string}>
  labels: ListLabel[]
  milestone: {title: string; url: string} | null
}

type HeaderProps = {
  data: HeaderData
  newIssueHref?: string
  labelHref: (name: string) => string
  onTitleSave?: (title: string) => Promise<void>
  /** Extra metadata rendered after the state label (pull requests: "x wants to merge…"). */
  metadataExtra?: React.ReactNode
}

export function Header({data, newIssueHref, labelHref, onTitleSave, metadataExtra}: HeaderProps) {
  const [isEditing, setIsEditing] = useState(false)

  useEffect(() => {
    document.title = `${data.title} · Issue #${data.number} · ${data.nameWithOwner}`
  }, [data.title, data.number, data.nameWithOwner])

  return (
    <>
      <ContentWrapper>
        {isEditing && onTitleSave ? (
          <HeaderEditor title={data.title} onSave={onTitleSave} onCancel={() => setIsEditing(false)} />
        ) : (
          <HeaderViewer data={data} newIssueHref={newIssueHref} onEditTitle={data.viewerCanUpdate && onTitleSave ? () => setIsEditing(true) : undefined} />
        )}
      </ContentWrapper>
      <ContentWrapper>
        <div data-testid="issue-metadata-fixed" className={metadataStyles.metadataContainer}>
          <div className={metadataStyles.metadataBorder}>
            <div className={metadataStyles.metadataContent}>
              <HeaderState state={data.state} stateReason={data.stateReason} />
              {metadataExtra}
            </div>
          </div>
        </div>
      </ContentWrapper>
      <ContentWrapper>
        <IssueMetadata data={data} labelHref={labelHref} />
      </ContentWrapper>
      <div className={styles.HeaderContentWrapper}>
        <ContentWrapper>
          <div className={styles.headerSpacer} />
        </ContentWrapper>
      </div>
    </>
  )
}

function HeaderViewer({data, newIssueHref, onEditTitle}: {data: HeaderData; newIssueHref?: string; onEditTitle?: () => void}) {
  const headerMenu = <HeaderMenu url={data.url} newIssueHref={newIssueHref} />
  return (
    <div aria-label="Header" role="region" data-testid="issue-header" className={viewerStyles.headerRegion}>
      <PageHeader className={viewerStyles.headerContainer}>
        <PageHeader.TitleArea className={viewerStyles.PageHeader_TitleArea}>
          <PageHeader.Title
            as="h1"
            className={clsx(viewerStyles.PageHeader_Title, viewerStyles.PageHeader_Title_container, viewerStyles.PageHeader_Title_marginRight)}
          >
            <bdi className={clsx('markdown-title', viewerStyles.issueTitle)} data-testid="issue-title">
              {data.title}
            </bdi>
            <span className="d-inline-flex flex-items-center gap-1">
              <span className={viewerStyles.issueNumberText}>&nbsp;#{data.number}</span>
              {onEditTitle && (
                <IconButton
                  icon={PencilIcon}
                  onClick={onEditTitle}
                  size="medium"
                  aria-label="Edit title"
                  description="Edit title"
                  variant="invisible"
                  data-testid="edit-issue-title-button"
                  className={viewerStyles.editTitleButton}
                />
              )}
            </span>
          </PageHeader.Title>
        </PageHeader.TitleArea>
        <PageHeader.ContextArea>
          <PageHeader.ContextAreaActions className={viewerStyles.PageHeader_ContextAreaActions}>{headerMenu}</PageHeader.ContextAreaActions>
        </PageHeader.ContextArea>
        <PageHeader.Actions className={clsx(viewerStyles.PageHeader_Actions, viewerStyles.PageHeader_Actions_container)}>{headerMenu}</PageHeader.Actions>
      </PageHeader>
    </div>
  )
}

function HeaderMenu({url, newIssueHref}: {url: string; newIssueHref?: string}) {
  const [copied, setCopied] = useState(false)
  return (
    <div className={menuStyles.menuActionsContainer}>
      <div className={clsx(menuStyles.buttonContainer, menuStyles.buttonContainer_container)}>
        {newIssueHref && (
          <Button as="a" href={newIssueHref} size="medium">
            New issue
          </Button>
        )}
      </div>
      <IconButton
        icon={CopyIcon}
        variant="invisible"
        aria-label={copied ? 'Copied!' : 'Copy link'}
        tooltipDirection="s"
        onClick={() => {
          void navigator.clipboard?.writeText(new URL(url, window.location.href).toString()).then(() => setCopied(true), () => undefined)
        }}
      />
    </div>
  )
}

function HeaderEditor({title, onSave, onCancel}: {title: string; onSave: (title: string) => Promise<void>; onCancel: () => void}) {
  const [value, setValue] = useState(title)
  const [error, setError] = useState<string>()
  const [saving, setSaving] = useState(false)
  const ref = useRef<HTMLInputElement>(null)
  useEffect(() => ref.current?.focus(), [])

  const commit = async () => {
    if (!value.trim()) {
      setError('Title cannot be blank')
      return
    }
    if (value === title) return onCancel()
    setSaving(true)
    try {
      await onSave(value.trim())
      onCancel()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not update the title')
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className={editorStyles.HeaderEditorContainer}>
      <TextInput
        ref={ref}
        aria-label="Issue title"
        value={value}
        onChange={e => {
          setError(undefined)
          setValue(e.target.value)
        }}
        onKeyDown={e => {
          if (e.key === 'Enter') void commit()
          if (e.key === 'Escape') onCancel()
        }}
        validationStatus={error ? 'error' : undefined}
        disabled={saving}
        block
        size="large"
      />
      <Button onClick={onCancel} disabled={saving}>
        Cancel
      </Button>
      <Button variant="primary" onClick={() => void commit()} loading={saving}>
        Save
      </Button>
    </div>
  )
}

export function HeaderState({state, stateReason}: {state: IssueStateType; stateReason: IssueStateReasonType}) {
  const {stateString, stateStatus} = useIssueState({state, stateReason, options: {longText: true}})
  return (
    <div>
      <StateLabel data-testid="header-state" status={stateStatus} className={stateStyles.stateLabel}>
        {stateString}
      </StateLabel>
    </div>
  )
}

/** Assignees / labels / milestone summary shown under the header on narrow screens. */
function IssueMetadata({data, labelHref}: {data: HeaderData; labelHref: (name: string) => string}) {
  if (!data.assignees.length && !data.labels.length && !data.milestone) return null
  return (
    <div className={issueMetadataStyles.issueMetadata}>
      {data.assignees.length > 0 && (
        <Metadata title="Assignees">
          <AvatarStack className={assigneesStyles.avatarStack}>
            {data.assignees.map(a => (
              <Link key={a.id} aria-label={`${a.login} is assigned`} href={a.profileHref}>
                <GitVaultAvatar alt={a.login} src={a.avatarUrl} className={assigneesStyles.avatar} />
              </Link>
            ))}
          </AvatarStack>
        </Metadata>
      )}
      {data.labels.length > 0 && (
        <Metadata title="Labels">
          <LabelsList labels={data.labels} labelHref={labelHref} />
        </Metadata>
      )}
      {data.milestone && (
        <Metadata title="Milestone">
          <Link href={data.milestone.url} aria-label={data.milestone.title} muted className={milestoneStyles.milestoneLink}>
            <MilestoneIcon size={16} />
            <Truncate title={data.milestone.title} className={clsx(milestoneStyles.milestoneTitle, milestoneStyles.truncatedText)}>
              {data.milestone.title}
            </Truncate>
          </Link>
        </Metadata>
      )}
    </div>
  )
}

const Metadata = ({title, children}: {title: string; children: React.ReactElement}) => (
  <div className={issueMetadataStyles.metadata}>
    <div className={issueMetadataStyles.metadataTitle}>{title}</div>
    <div className={issueMetadataStyles.metadataValue}>{children}</div>
  </div>
)
