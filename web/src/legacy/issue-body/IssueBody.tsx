/*
 * Issue description. Legacy sources: packages/issue-body/IssueBody.tsx,
 * components/IssueBodyHeader.tsx, IssueBodyHeaderAuthor.tsx, IssueBodyHeaderActions.tsx (the kebab
 * menu, via CommentActions) and IssueBodyViewer.tsx. CSS modules copied unchanged.
 *
 * Changed: plain props from the REST issue; editing uses the ported CommentBox; no reactions, edit
 * history, sub-issues, pinned comment or task-list editing.
 */
import {Label, Link} from '@primer/react'
import {clsx} from 'clsx'
import {useState} from 'react'

import {IssueRelativeTime} from '../ago/Ago'
import {CommentBox} from '../comment-box/CommentBox'
import activityHeaderStyles from '../commenting/ActivityHeader.module.css'
import avatarStyles from '../commenting/Avatar.module.css'
import {CommentActions} from '../commenting/CommentActions'
import {CommentAuthorAssociation} from '../commenting/CommentHeaderBadge'
import {GitVaultAvatar} from '../gitvault-avatar/GitVaultAvatar'
import {MarkdownViewer} from '../markdown-viewer/MarkdownViewer'
import issueBodyStyles from './IssueBody.module.css'
import headerStyles from './IssueBodyHeader.module.css'
import authorStyles from './IssueBodyHeaderAuthor.module.css'
import viewerStyles from './IssueBodyViewer.module.css'

export type IssueBodyData = {
  body: string
  createdAt: string | null
  url: string
  authorAssociation: string
  viewerDidAuthor: boolean
  viewerCanUpdate: boolean
  isPullRequest?: boolean
  author: {login: string; avatarUrl: string; profileHref?: string; isBot?: boolean} | null
  repository: {isPrivate: boolean; name: string; owner: {login: string}}
}

type IssueBodyProps = {
  data: IssueBodyData
  onReply?: (quotedText: string) => void
  onSaveBody?: (body: string) => Promise<void>
  issueHref?: (n: number) => string
  userHref?: (login: string) => string
  highlighted?: boolean
}

const GHOST = {login: 'ghost', avatarUrl: '', profileHref: undefined, isBot: false}

export function IssueBody({data, onReply, onSaveBody, issueHref, userHref, highlighted}: IssueBodyProps) {
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState(data.body)
  const [saving, setSaving] = useState(false)
  const {login, avatarUrl, profileHref} = data.author ?? GHOST

  const save = async () => {
    if (!onSaveBody) return
    setSaving(true)
    try {
      await onSaveBody(draft)
      setEditing(false)
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className={issueBodyStyles.outerContainer}>
      <div className={`${avatarStyles.avatarOuter} ${issueBodyStyles.avatarOuterWrapper}`}>
        <Link href={profileHref} aria-label={`@${login}'s profile`} className={profileHref ? avatarStyles.avatarLink : avatarStyles.avatarWithoutLink}>
          <GitVaultAvatar src={avatarUrl} size={40} alt={`@${login}`} className={avatarStyles.issueViewerAvatar} />
        </Link>
      </div>
      <div data-testid="issue-body" className={clsx('react-issue-body', issueBodyStyles.innerContainer, highlighted && issueBodyStyles.highlighted)}>
        <h2 className="sr-only">Issue body</h2>
        <div className={issueBodyStyles.headerRow}>
          <div className={clsx(issueBodyStyles.commentBorder, data.viewerDidAuthor && issueBodyStyles.commentBorderAuthor)}>
            <IssueBodyHeader
              data={data}
              actions={
                <CommentActions
                  url={data.url}
                  body={data.body}
                  viewerCanUpdate={data.viewerCanUpdate && !!onSaveBody}
                  onReplySelect={onReply}
                  onEdit={() => {
                    setDraft(data.body)
                    setEditing(true)
                  }}
                  label="Issue body actions"
                />
              }
            />
            {editing ? (
              <div className={issueBodyStyles.editorWrapper}>
                <CommentBox
                  value={draft}
                  onChange={setDraft}
                  disabled={saving}
                  label="Issue body"
                  placeholder="Type your description here…"
                  saveButtonText="Save"
                  onSave={() => void save()}
                  onCancel={() => setEditing(false)}
                  issueHref={issueHref}
                  userHref={userHref}
                />
              </div>
            ) : (
              <div className={viewerStyles.IssueBody} data-testid="issue-body-viewer">
                <MarkdownViewer markdown={data.body} issueHref={issueHref} userHref={userHref} />
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  )
}

function IssueBodyHeader({data, actions}: {data: IssueBodyData; actions?: React.ReactNode}) {
  const {login, avatarUrl, profileHref, isBot} = data.author ?? GHOST
  const timeElement = data.createdAt ? <IssueRelativeTime datetime={data.createdAt} className={headerStyles.RelativeTime} /> : null
  return (
    <div className={clsx(headerStyles.IssueBodyHeaderContainer, data.viewerDidAuthor ? headerStyles.viewerDidAuthor : headerStyles.viewerDidNotAuthor)}>
      <div className={clsx(activityHeaderStyles.activityHeader, headerStyles.activityHeaderWrapper)}>
        <div className={clsx(avatarStyles.avatarInner, headerStyles.avatarContainer, data.isPullRequest && headerStyles.pullRequestAvatar)}>
          <Link href={profileHref} aria-label={`@${login}'s profile`} className={profileHref ? avatarStyles.avatarLink : avatarStyles.avatarWithoutLink}>
            <GitVaultAvatar size={24} src={avatarUrl} alt={`@${login}`} />
          </Link>
        </div>
        <div className={clsx(activityHeaderStyles.narrowViewportWrapper, headerStyles.narrowViewportWrapper)}>
          <div className={headerStyles.titleSection}>
            <Link href={profileHref} data-testid="issue-body-header-author" className={clsx(authorStyles.authorLoginLink, !profileHref && authorStyles.noProfileLink)}>
              {login}
            </Link>
          </div>
          {isBot && <Label variant="secondary">bot</Label>}
          <div className={clsx(activityHeaderStyles.footer, headerStyles.footerSection)}>
            <span>{data.isPullRequest ? 'created ' : 'opened '}</span>
            {timeElement && (
              <Link href={data.url} data-testid="issue-body-header-link" className={headerStyles.dateLink}>
                {timeElement}
              </Link>
            )}
            {data.isPullRequest && <Label className={headerStyles.authorLabel}>Author</Label>}
          </div>
        </div>
        <div className={clsx(activityHeaderStyles.narrowViewportWrapper, headerStyles.actionsWrapper)}>
          <div className={clsx(activityHeaderStyles.edits, headerStyles.editsSection)} />
          <div className={headerStyles.badgesSection}>
            <div className={headerStyles.badgeGroup}>
              {!data.repository.isPrivate && (
                <CommentAuthorAssociation
                  association={data.authorAssociation}
                  viewerDidAuthor={data.viewerDidAuthor}
                  org={data.repository.owner.login}
                  repo={data.repository.name}
                />
              )}
            </div>
            <div className={headerStyles.actionsSection}>{actions}</div>
          </div>
        </div>
      </div>
    </div>
  )
}
