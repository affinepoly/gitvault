/*
 * Legacy source: packages/assignees/Assignees.tsx and AssigneeVisual.tsx.
 * Changed: no hovercards, analytics, Copilot avatars or nested agent rows; links open in the app.
 */
import {ActionList} from '@primer/react'

import {GitVaultAvatar} from '../gitvault-avatar/GitVaultAvatar'
import styles from './Assignees.module.css'

export type Assignee = {
  login: string
  avatarUrl: string
  profileResourcePath?: string
  id: string | number
}

const sortByLogin = (a: Assignee, b: Assignee) => a.login.localeCompare(b.login)

export function Assignees({assignees, testId}: {assignees: Assignee[]; testId?: string}) {
  return (
    <ActionList variant="full" className={styles.assigneesList}>
      {[...assignees].sort(sortByLogin).map(({login, avatarUrl, profileResourcePath, id}) => (
        <ActionList.LinkItem key={id} href={profileResourcePath}>
          <ActionList.LeadingVisual>
            <GitVaultAvatar src={avatarUrl} size={20} alt={`@${login}`} />
          </ActionList.LeadingVisual>
          <div data-testid={testId} className={styles.assigneeNameLabel}>
            {login}
          </div>
        </ActionList.LinkItem>
      ))}
    </ActionList>
  )
}
