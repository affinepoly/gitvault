// Legacy source: packages/timeline-items/components/row/EventActor.tsx and GhostActor.tsx.
// Changed: no hovercards, no Copilot/agent avatars; ProfileReference is the plain login.
import {Link} from '@primer/react'

import {GitVaultAvatar} from '../../gitvault-avatar/GitVaultAvatar'
import styles from './row.module.css'

export const GHOST_LOGIN = 'ghost'

/** The actor fields a timeline row needs (legacy `IssueViewerTimelineEventActor`). */
export type EventActorFragment = {
  login: string
  avatarUrl: string
  profileResourcePath?: string
  name?: string | null
  __typename?: string
}

type EventActorProps = {
  actor: EventActorFragment | null
  showAvatarOnly: boolean
}

export function GhostActor(): React.ReactElement {
  return <span>{GHOST_LOGIN} </span>
}

export function EventActor({actor, showAvatarOnly}: EventActorProps): React.ReactElement {
  if (!actor || !actor.login) return <GhostActor />
  const {login, avatarUrl, profileResourcePath} = actor

  return (
    <div className={styles.eventActorContainer}>
      <Link data-testid="actor-link" role="link" href={profileResourcePath} className={styles.eventActorLink} muted>
        <GitVaultAvatar src={avatarUrl} size={16} className={styles.alignSelfCenter} />
        {!showAvatarOnly && <span className={styles.eventProfileReference}>{login}</span>}
      </Link>
    </div>
  )
}
