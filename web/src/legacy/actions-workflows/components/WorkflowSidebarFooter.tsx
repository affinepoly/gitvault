// Legacy source: packages/actions-workflows/components/WorkflowSidebarFooter.tsx (imports rewritten to local paths, otherwise unchanged).
import {CollapsibleNavList} from '../../layout-primitives/CollapsibleNavList/CollapsibleNavList'
import {CollapsibleSidebar} from '../../layout-primitives/CollapsibleSidebar/CollapsibleSidebar'
import {CacheIcon, MeterIcon, RocketIcon, ServerIcon, VerifiedIcon, type Icon} from '@primer/octicons-react'
import {useMemo} from 'react'
import {SidebarNavItem} from './SidebarNavItem'
import styles from './WorkflowSidebar.module.css'

interface ManagementItem {
  label: string
  href: string
  icon: Icon
  external?: boolean
}

export interface WorkflowSidebarFooterProps {
  owner: string
  repo: string
  showDeployments: boolean
  showAttestations: boolean
  showRunners: boolean
  showUsageMetrics: boolean
}

export function WorkflowSidebarFooter({
  owner,
  repo,
  showDeployments,
  showAttestations,
  showRunners,
  showUsageMetrics,
}: WorkflowSidebarFooterProps) {
  const managementItems = useMemo<ManagementItem[]>(() => {
    const items: ManagementItem[] = [{label: 'Caches', href: `/${owner}/${repo}/actions/caches`, icon: CacheIcon}]
    if (showDeployments) {
      items.push({label: 'Deployments', href: `/${owner}/${repo}/deployments`, icon: RocketIcon, external: true})
    }
    if (showAttestations) {
      items.push({label: 'Attestations', href: `/${owner}/${repo}/attestations`, icon: VerifiedIcon, external: true})
    }
    if (showRunners) {
      items.push({label: 'Runners', href: `/${owner}/${repo}/settings/actions/runners`, icon: ServerIcon})
    }
    if (showUsageMetrics) {
      items.push(
        {label: 'Usage metrics', href: `/${owner}/${repo}/actions/usage`, icon: MeterIcon, external: true},
        {
          label: 'Performance metrics',
          href: `/${owner}/${repo}/actions/performance`,
          icon: MeterIcon,
          external: true,
        },
      )
    }
    return items
  }, [owner, repo, showAttestations, showDeployments, showRunners, showUsageMetrics])

  return (
    <div className={styles.managementFooter}>
      <CollapsibleNavList aria-label="Actions management" className={styles.managementNav}>
        {managementItems.map(item => (
          <SidebarNavItem
            key={item.label}
            label={item.label}
            href={item.href}
            icon={item.icon}
            external={item.external}
          />
        ))}
      </CollapsibleNavList>
      <CollapsibleSidebar.Toggle />
    </div>
  )
}

WorkflowSidebarFooter.displayName = 'WorkflowSidebarFooter'
