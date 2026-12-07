// Ported from legacy packages/repos-branches/components/UpdatedBy.tsx. Changed: hovercards
// dropped; `GitVaultAvatar` -> our `UserAvatar` (identicon fallback); profile links go through
// react-router. New: when the commit author has no account (`path` empty) the avatar is shown
// without a link, with the git author name as its title (Primer `Tooltip` needs an
// interactive child), instead of nothing. An empty `updatedAt`
// (head commit not loaded) renders no time.
import { RelativeTime } from '../../components/RelativeTime'
import {Link} from 'react-router-dom'

import {UserAvatar} from '../../shell/UserAvatar'
import type {Author} from './types'

import styles from './UpdatedBy.module.css'

interface UpdatedByProps {
  user?: Author
  updatedAt: string
  deletedAt?: string
}

export function UpdatedBy({user, updatedAt, deletedAt = undefined}: UpdatedByProps) {
  const datetime = deletedAt || updatedAt
  return (
    <div className={styles.Container}>
      {user &&
        (user.path ? (
          <Link to={user.path} className={styles.UserLink} aria-label={user.login}>
            <span className={styles.GitVaultAvatar}>
              <UserAvatar login={user.login} src={user.avatarUrl || undefined} size={16} square={user.path.startsWith('/apps/')} />
            </span>
          </Link>
        ) : (
          <span className={styles.UserLink} title={user.name}>
            <span className={styles.GitVaultAvatar}>
              <UserAvatar login={user.name} size={16} />
            </span>
          </span>
        ))}
      {deletedAt && <span>Deleted</span>}&nbsp;
      {datetime ? <RelativeTime datetime={datetime} tense="past" /> : null}
    </div>
  )
}
