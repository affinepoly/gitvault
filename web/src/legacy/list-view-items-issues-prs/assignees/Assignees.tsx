// Legacy sources: packages/list-view-items-issues-prs/components/assignees/Assignees.tsx and Assignee.tsx.
// Changed: assignees are REST users (no Relay pagination fragment); Copilot and agent assignees are out of scope,
// so `filter="agents"` renders nothing and hovercard attributes are dropped.
import {AvatarStack, Link} from '@primer/react'
import {clsx} from 'clsx'

import type {SimpleUser} from '../../../api/issues'
import {GitVaultAvatar} from '../../gitvault-avatar/GitVaultAvatar'
import assigneeStyles from './Assignee.module.css'
import styles from './Assignees.module.css'

export type AssigneesFilter = 'agents' | 'users'

type AssigneeProps = {
  login: string
  avatarUrl: string
  className?: string
  square?: boolean
  getAssigneeHref: (assignee: string) => string
}

export function Assignee({login, avatarUrl, getAssigneeHref, className, square = false}: AssigneeProps) {
  return (
    <Link
      aria-label={`${login} is assigned`}
      href={getAssigneeHref(login)}
      className={clsx(className, 'pc-AvatarItem', styles.assigneeIconLink)}
    >
      <GitVaultAvatar
        key={login}
        alt={login}
        src={avatarUrl}
        square={square}
        className={clsx(assigneeStyles.AssigneeAvatar, square && assigneeStyles.squareAvatar)}
      />
    </Link>
  )
}

type AssigneesProps = {
  assignees: SimpleUser[]
  filter?: AssigneesFilter
  /**
   * Href getter for the assignee badge links
   * @param name - name of the assignee
   * @returns URL to the assignee
   */
  getAssigneeHref: (assignee: string) => string
}

export function Assignees({assignees, getAssigneeHref, filter}: AssigneesProps) {
  if (filter === 'agents' || !assignees.length) {
    return null
  }

  const assigneeAvatars = assignees.map(assignee => (
    <Assignee
      key={assignee.id}
      login={assignee.login}
      avatarUrl={assignee.avatar_url ?? ''}
      getAssigneeHref={getAssigneeHref}
    />
  ))
  return assigneeAvatars.length === 1 ? (
    assigneeAvatars[0]
  ) : (
    <AvatarStack alignRight className={styles.AssigneesAvatarStack} shape="circle">
      {assigneeAvatars}
    </AvatarStack>
  )
}
