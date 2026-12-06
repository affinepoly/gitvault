// Legacy source: packages/memex/src/client/components/common/assignee-stack.tsx (CSS copied unchanged).
// Changed: avatars use the local UserAvatar (identicon fallback); clicking an avatar does not toggle a filter
// (no filter bar here), so avatars are plain, non-focusable images with a `title` (Primer's Tooltip needs an
// interactive child); Copilot avatars dropped; `UserNameDisplayContext` dropped (logins only).
import {AvatarStack} from '@primer/react'
import {clsx} from 'clsx'

import type {SimpleUser} from '../../../../api/issues'
import {UserAvatar} from '../../../../shell/UserAvatar'
import styles from './assignee-stack.module.css'

type Props = {
  assignees?: SimpleUser[]
  alignRight?: boolean
  size?: number
}

function joinOxford(names: string[]): string {
  if (names.length <= 2) return names.join(' and ')
  return `${names.slice(0, -1).join(', ')}, and ${names.at(-1)}`
}

export const AssigneeStack = ({assignees, alignRight = false, size = 20}: Props) => {
  if (assignees === undefined || assignees.length === 0) {
    return null
  }
  const names = assignees.map(a => a.login)

  return (
    <figure className={styles.assigneeStackWrapper}>
      <figcaption className="sr-only">Assignees: {joinOxford(alignRight ? [...names].reverse() : names)}</figcaption>
      <AvatarStack alignRight={alignRight} className={styles.AvatarStack}>
        {assignees.map(assignee => (
          <span key={assignee.id} className={clsx('memex-AvatarItem')}>
            <span className={styles.clickableAvatarWrapper} title={assignee.login}>
              <UserAvatar login={assignee.login} src={assignee.avatar_url || undefined} size={size} />
            </span>
          </span>
        ))}
      </AvatarStack>
    </figure>
  )
}
