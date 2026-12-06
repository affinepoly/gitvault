// Ported from legacy packages/bypass-actors/components/BypassAvatar.tsx (and its CSS module).
// Changed: GitVaultAvatar comes from the ported ../../gitvault-avatar.
import {GitVaultAvatar} from '../../gitvault-avatar/GitVaultAvatar'
import type {FC} from 'react'
import {
  EyeIcon,
  PencilIcon,
  PersonIcon,
  PeopleIcon,
  ToolsIcon,
  RepoPushIcon,
  type Icon,
  KeyIcon,
} from '@primer/octicons-react'
import type {BypassActorType} from '../bypass-actors-types'

import styles from './BypassAvatar.module.css'

const roleIconMap: {[key: string]: Icon} = {
  Write: PencilIcon,
  Maintain: ToolsIcon,
  'Repository admin': EyeIcon,
  'Organization admin': EyeIcon,
}

export const BypassAvatar: FC<{
  baseUrl: string
  id: string | number | null
  name: string
  type: BypassActorType
  size?: number
  preferredAvatarUrl?: string
}> = ({baseUrl, id, type, name, size = 16, preferredAvatarUrl}) => {
  if (type === 'Team') {
    return <GitVaultAvatar alt={name} src={preferredAvatarUrl || `${baseUrl}/t/${id}`} size={size} />
  }
  if (type === 'Integration') {
    return <GitVaultAvatar alt={name} src={preferredAvatarUrl || `${baseUrl}/in/${id}`} size={size} />
  }
  if (type === 'RepositoryRole' || type === 'OrganizationAdmin') {
    const RoleIcon = roleIconMap[name] || PersonIcon
    return <RoleIcon className={styles.Octicon} />
  }
  if (type === 'DeployKey') {
    return <KeyIcon className={styles.Octicon} />
  }
  if (type === 'BusinessTeam') {
    return <PeopleIcon className={styles.Octicon} />
  }
  if (type === 'EnterpriseOwner') {
    return <PeopleIcon className={styles.Octicon} />
  }
  if (type === 'RepositoryMigration') {
    return <RepoPushIcon className={styles.Octicon} />
  }
  if (type === 'EnterpriseRole') {
    return <PeopleIcon className={styles.Octicon} />
  }
  if (type === 'OrganizationRole') {
    return <PeopleIcon className={styles.Octicon} />
  }
  if (type === 'User') {
    return <GitVaultAvatar alt={name} src={preferredAvatarUrl || `${baseUrl}/u/${id}`} size={size} />
  }
  return null
}
