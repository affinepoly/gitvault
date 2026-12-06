// Legacy source: packages/actions-workflows/components/SidebarNavItem.tsx (imports rewritten; app-relative
// hrefs of hard-navigation items get the `#` of the hash router).
import {useCollapsibleSidebarContext} from '../../layout-primitives/CollapsibleSidebar/CollapsibleSidebar'
import {CollapsibleNavList} from '../../layout-primitives/CollapsibleNavList/CollapsibleNavList'
import {useSidebarPageLayoutActions} from '../../layout-primitives/SidebarPageLayout/SidebarPageLayout'
import {SidebarTooltip} from '../../layout-primitives/SidebarTooltip/SidebarTooltip'
import {Link} from '../../shims/react-router'
import {ArrowUpRightIcon, type Icon} from '@primer/octicons-react'
import type {ComponentProps} from 'react'

interface SidebarNavItemProps {
  id?: string
  label: string
  href: string
  icon: Icon
  isCurrent?: boolean
  spaEnabled?: boolean
  external?: boolean
}

export function SidebarNavItem({
  id,
  label,
  href,
  icon: IconComponent,
  isCurrent = false,
  spaEnabled = false,
  external = false,
}: SidebarNavItemProps) {
  const {visualIsExpanded} = useCollapsibleSidebarContext()
  const {closeDialog} = useSidebarPageLayoutActions()
  const item = spaEnabled ? (
    <CollapsibleNavList.Item
      id={id}
      as={Link}
      {...({to: href} as unknown as ComponentProps<typeof CollapsibleNavList.Item>)}
      aria-current={isCurrent ? 'page' : undefined}
      onClick={closeDialog}
    >
      <CollapsibleNavList.LeadingVisual>
        <IconComponent />
      </CollapsibleNavList.LeadingVisual>
      {label}
      {external && visualIsExpanded ? (
        <CollapsibleNavList.TrailingVisual>
          <ArrowUpRightIcon />
        </CollapsibleNavList.TrailingVisual>
      ) : null}
    </CollapsibleNavList.Item>
  ) : (
    <CollapsibleNavList.Item id={id} href={href.startsWith('/') ? `#${href}` : href} aria-current={isCurrent ? 'page' : undefined}>
      <CollapsibleNavList.LeadingVisual>
        <IconComponent />
      </CollapsibleNavList.LeadingVisual>
      {label}
      {external && visualIsExpanded ? (
        <CollapsibleNavList.TrailingVisual>
          <ArrowUpRightIcon />
        </CollapsibleNavList.TrailingVisual>
      ) : null}
    </CollapsibleNavList.Item>
  )

  return visualIsExpanded ? item : <SidebarTooltip text={label}>{item}</SidebarTooltip>
}

SidebarNavItem.displayName = 'SidebarNavItem'
