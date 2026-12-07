/*
 * Legacy source: packages/commenting/components/ActivityHeader.tsx.
 * Changed: no hovercards, sponsors/spammy/pinned badges, automated-reviewer identities or edit
 * history (the REST comment has no edit history); `issue_inline_avatars` is off, but review
 * thread comments pass `forceInlineAvatar` like legacy ReviewThreadComment does.
 * The markup and class names are unchanged.
 */
import {DotFillIcon} from '@primer/octicons-react'
import { Label, Link } from '@primer/react'
import { RelativeTime } from '../../components/RelativeTime'
import {clsx} from 'clsx'

import {IssueRelativeTime} from '../ago/Ago'
import {GitVaultAvatar} from '../gitvault-avatar/GitVaultAvatar'
import styles from './ActivityHeader.module.css'
import avatarStyles from './Avatar.module.css'
import {CommentAuthorAssociation, CommentHeaderBadge, CommentSubjectAuthor} from './CommentHeaderBadge'

export type ActivityData = {
  authorAssociation: string
  createdAt: string
  isHidden: boolean
  minimizedReason: string | null | undefined
  repository: {isPrivate: boolean; name: string; owner: {login: string}}
  url: string
  state?: string
}

export const CommentAuthorTypes = {
  Bot: 'Bot',
  Mannequin: 'Mannequin',
  User: 'User',
} as const

export type CommentAuthorType = (typeof CommentAuthorTypes)[keyof typeof CommentAuthorTypes]

type ActivityHeaderProps = {
  actions?: React.ReactElement
  additionalHeaderMessage?: React.ReactElement
  afterDateContent?: React.ReactElement
  badges?: React.ReactElement
  lastEditedByMessage?: React.ReactElement
  avatarUrl: string
  comment: ActivityData
  commentSubjectAuthorLogin?: string
  commentSubjectType?: string
  isMinimized: boolean
  commentAuthorLogin: string
  /** Router-ready profile href (e.g. `/login`); omitted for mannequins. */
  profileHref?: string
  viewerDidAuthor?: boolean
  isReply?: boolean
  commentAuthorType?: CommentAuthorType
  headingAs?: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6'
  id?: string
  noContainerStyles?: boolean
  forceInlineAvatar?: boolean
}

const authorLabel = (isBot: boolean) => (isBot ? 'bot' : 'mannequin')

export function ActivityHeader({
  actions,
  afterDateContent,
  badges,
  comment,
  commentAuthorType,
  commentAuthorLogin,
  profileHref,
  isMinimized = false,
  avatarUrl,
  lastEditedByMessage,
  additionalHeaderMessage,
  viewerDidAuthor = false,
  commentSubjectAuthorLogin,
  commentSubjectType,
  isReply = false,
  headingAs: HeadingElement = 'h3',
  id,
  noContainerStyles = false,
  forceInlineAvatar = false,
}: ActivityHeaderProps) {
  const showContainerStyles = !noContainerStyles && !isReply
  const commentHidden = !!comment.minimizedReason || comment.isHidden
  const isBot = commentAuthorType === CommentAuthorTypes.Bot
  const showTypeLabel = isBot || commentAuthorType === CommentAuthorTypes.Mannequin
  const createdAt = new Date(comment.createdAt)

  const subText = (
    <>
      {additionalHeaderMessage && <span className={styles.HeaderMutedText}>{additionalHeaderMessage}</span>}
      <span className={styles.HeaderMutedText}>
        <Link href={comment.url} className={styles.HeaderLink}>
          <IssueRelativeTime datetime={comment.createdAt} />
        </Link>
      </span>
      {afterDateContent}
      {commentHidden && (
        <span className={styles.HeaderMutedTextNoEllipsis}>
          {' '}
          &middot;{' '}
          {comment.minimizedReason ? (
            <span>This comment was marked as {comment.minimizedReason.replace(/_/g, '-').toLowerCase()}</span>
          ) : (
            <span>This comment has been hidden</span>
          )}
        </span>
      )}
      {lastEditedByMessage && !commentHidden && lastEditedByMessage}
    </>
  )

  return (
    <div
      id={id}
      data-testid="comment-header"
      className={clsx(
        styles.ActivityHeaderContainer,
        showContainerStyles && styles.containerBase,
        showContainerStyles && viewerDidAuthor && styles.containerViewerDidAuthor,
        showContainerStyles && isMinimized && styles.containerMinimized,
        showContainerStyles && forceInlineAvatar && styles.containerForceInlineAvatarPadding,
      )}
    >
      <div className={clsx(styles.activityHeader, styles.ActivityHeaderGridLayout, !lastEditedByMessage && !forceInlineAvatar && styles.gridLayoutPaddingBottom)}>
        <HeadingElement className="sr-only">
          {commentAuthorLogin} {isReply ? 'replied' : 'commented'}{' '}
          <RelativeTime date={createdAt}>
            on {createdAt.toLocaleDateString('en-US', {month: 'short', day: 'numeric', year: 'numeric'})}{' '}
          </RelativeTime>
        </HeadingElement>
        <div className={clsx(!forceInlineAvatar && avatarStyles.avatarInner, styles.AvatarContainer, !forceInlineAvatar && styles.avatarHiddenOnMedium)}>
          <Link href={profileHref} className={profileHref ? avatarStyles.avatarLink : avatarStyles.avatarWithoutLink} aria-label={`@${commentAuthorLogin}'s profile`}>
            <GitVaultAvatar
              src={avatarUrl}
              alt={`@${commentAuthorLogin}`}
              size={24}
              className={commentHidden ? avatarStyles.hiddenActivityAvatar : avatarStyles.activityAvatar}
            />
          </Link>
        </div>
        <div className={clsx(styles.narrowViewportWrapper, styles.CommentHeaderContentContainer)} data-testid="comment-header-left-side-items">
          <div className={styles.TitleContainer}>
            {profileHref ? (
              <Link
                href={profileHref}
                data-testid="avatar-link"
                className={clsx(styles.AuthorName, styles.AuthorLink, commentHidden ? 'color-fg-muted' : 'color-fg-default')}
              >
                {commentAuthorLogin}
              </Link>
            ) : (
              <span data-testid="avatar-name" className={clsx(styles.AuthorName, commentHidden ? 'color-fg-muted' : 'color-fg-default')}>
                {commentAuthorLogin}
              </span>
            )}
            {showTypeLabel && (
              <Label variant="secondary" className="ml-1">
                {authorLabel(isBot)}
              </Label>
            )}
          </div>
          <div className={clsx(styles.footer, styles.FooterContainer)}>{subText}</div>
        </div>
        <div data-testid="comment-header-right-side-items" className={clsx(styles.narrowViewportWrapper, styles.ActionsContainer)}>
          <div className={styles.BadgesContainer}>
            <div className={styles.BadgesGroupContainer}>
              {comment.state?.toUpperCase() === 'PENDING' && (
                <CommentHeaderBadge
                  leadingElement={<DotFillIcon />}
                  label="Pending"
                  ariaLabel="This review comment is pending"
                  testId="pending-badge"
                  variant="attention"
                  className={styles.CommentHeaderBadge}
                />
              )}
              {!comment.repository.isPrivate && !commentHidden && !isMinimized && (
                <CommentAuthorAssociation
                  association={comment.authorAssociation}
                  viewerDidAuthor={viewerDidAuthor}
                  org={comment.repository.owner.login}
                  repo={comment.repository.name}
                />
              )}
              {commentAuthorLogin === commentSubjectAuthorLogin && (
                <CommentSubjectAuthor viewerDidAuthor={viewerDidAuthor} subjectType={commentSubjectType} />
              )}
              {badges}
            </div>
            <div className={styles.ActionsButtonsContainer}>{actions}</div>
          </div>
        </div>
      </div>
    </div>
  )
}
