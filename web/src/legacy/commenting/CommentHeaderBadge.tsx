/*
 * Legacy sources: packages/commenting/components/CommentHeaderBadge.tsx,
 * CommentAuthorAssociation.tsx, CommentSubjectAuthor.tsx and constants/labels.ts.
 * Changed: the portal tooltip is a native `title` (Primer's Tooltip requires an interactive child).
 */
import {Label, type LabelProps} from '@primer/react'
import {clsx} from 'clsx'

import styles from './CommentHeaderBadge.module.css'

type Props = LabelProps & {
  label: string
  ariaLabel: string
  className?: string
  testId: string
  viewerDidAuthor?: boolean
  leadingElement?: React.ReactNode
}

export const CommentHeaderBadge = ({label, ariaLabel, testId, viewerDidAuthor, variant, leadingElement, className}: Props) => (
  <Label
    variant={variant || 'secondary'}
    data-testid={testId}
    aria-label={ariaLabel}
    title={ariaLabel}
    className={clsx(viewerDidAuthor && styles.viewerDidAuthor, className)}
  >
    {leadingElement}
    {label}
  </Label>
)

const MAP_ASSOCIATION: Record<string, string> = {
  MEMBER: 'Member',
  OWNER: 'Owner',
  MANNEQUIN: 'Mannequin',
  COLLABORATOR: 'Collaborator',
  CONTRIBUTOR: 'Contributor',
  FIRST_TIME_CONTRIBUTOR: 'First-time contributor',
  FIRST_TIMER: 'First-time GitVault contributor',
  NONE: '',
}

type LabelMapper = (args: {viewerDidAuthor: boolean; org?: string; repo?: string}) => string

const MAP_ASSOCIATION_LABELS: Record<string, LabelMapper> = {
  MEMBER: ({viewerDidAuthor, org}) => `${viewerDidAuthor ? 'You are' : 'This user is'} a member of the ${org} organization.`,
  OWNER: ({viewerDidAuthor, repo}) => `${viewerDidAuthor ? 'You are' : 'This user is'} the owner of the ${repo} repository.`,
  MANNEQUIN: () => `This is a mannequin user.`,
  COLLABORATOR: ({viewerDidAuthor, repo}) =>
    `${viewerDidAuthor ? 'You have' : 'This user has'} been invited to collaborate on the ${repo} repository.`,
  CONTRIBUTOR: ({viewerDidAuthor, repo}) =>
    `${viewerDidAuthor ? 'You have' : 'This user has'} previously committed to the ${repo} repository.`,
  FIRST_TIME_CONTRIBUTOR: ({viewerDidAuthor, repo}) =>
    `${viewerDidAuthor ? 'You are' : 'This user is'} a first-time contributor to the ${repo} repository.`,
  FIRST_TIMER: ({viewerDidAuthor}) => `${viewerDidAuthor ? 'This is your' : "This user's"} first pull request on GitVault.`,
  NONE: () => '',
}

export type CommentAuthorAssociationProps = {
  association: string
  viewerDidAuthor?: boolean
  org: string
  repo: string
}

export const CommentAuthorAssociation = ({association, org, repo, viewerDidAuthor}: CommentAuthorAssociationProps) => {
  const key = MAP_ASSOCIATION[association] ? association : 'NONE'
  const label = MAP_ASSOCIATION[key]
  const mapper = MAP_ASSOCIATION_LABELS[key]
  if (key === 'NONE' || !label || !mapper) return null
  return (
    <CommentHeaderBadge
      label={label}
      ariaLabel={mapper({viewerDidAuthor: viewerDidAuthor ?? false, org, repo})}
      testId="comment-author-association"
      viewerDidAuthor={viewerDidAuthor}
    />
  )
}

const commentSubjectAuthorLabel = (viewerDidAuthor: boolean, subjectType = 'comment') =>
  `${viewerDidAuthor ? 'You are' : 'This user is'} the author of this ${subjectType}.`

export const CommentSubjectAuthor = ({viewerDidAuthor, subjectType}: {viewerDidAuthor?: boolean; subjectType?: string}) => (
  <CommentHeaderBadge
    viewerDidAuthor={viewerDidAuthor}
    ariaLabel={commentSubjectAuthorLabel(viewerDidAuthor ?? false, subjectType)}
    label="Author"
    testId="comment-subject-author"
  />
)
