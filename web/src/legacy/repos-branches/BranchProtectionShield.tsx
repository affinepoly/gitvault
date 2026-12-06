// Ported from legacy packages/repos-branches/components/BranchProtectionShield.tsx. Changed:
// `usePortalTooltip` -> a native `title` (Primer `Tooltip` needs an interactive child, so
// `isLarge`, which only picked the tooltip direction, is unused); the rulesets button links through react-router. Our API
// only reports `protected`, so in practice only the branch-protections shield shows.
import {IconButton} from '@primer/react'

import {ShieldIcon} from '@primer/octicons-react'
import {Link} from 'react-router-dom'
import useIsBranchProtected from './use-is-branch-protected'
import type {Branch} from './types'

import styles from './BranchProtectionShield.module.css'

interface BranchProtectionShieldProps extends Pick<Branch, 'name' | 'rulesetsPath' | 'protectedByBranchProtections'> {
  isLarge: boolean
}

export default function BranchProtectionShield({isLarge: _isLarge, ...branch}: BranchProtectionShieldProps) {
  const {isProtectedBy} = useIsBranchProtected(branch)

  if (isProtectedBy.branchProtections) {
    return (
      <div data-testid="branch-protection-shield" title="This branch is protected by branch protections">
        <ShieldIcon size={16} aria-label="This branch is protected by branch protections" className={styles.ShieldIcon} />
      </div>
    )
  }

  if (isProtectedBy.rulesets && branch.rulesetsPath) {
    return <IconButton as={Link} to={branch.rulesetsPath} variant="invisible" icon={ShieldIcon} aria-label="View rules" />
  }
  return null
}
