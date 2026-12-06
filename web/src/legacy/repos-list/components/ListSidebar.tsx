// Legacy source: packages/repos-list/components/ListSidebar.tsx, SidebarLinkIcon.tsx and
// utils/sidebar-link.ts. Ported: the CollapsibleNavList layout (layout-primitives) and analytics
// are dropped, so the NavList variant and the collapsed dialog button remain.
import {TriangleDownIcon} from '@primer/octicons-react'
import {Button, NavList, Truncate} from '@primer/react'
import {Dialog} from '@primer/react/experimental'
import {clsx} from 'clsx'
import {useRef, useState} from 'react'

import {getIconColorClassName, getIconComponent, type SidebarLink} from '../types/sidebar-link'
import styles from './ListSidebar.module.css'

interface ListSidebarProps {
  links: SidebarLink[]
  onSelectLink: (linkItem: SidebarLink) => void
  selectedLink: string
}

export function SidebarLinkIcon({name, color}: {name: string; color: string}) {
  const IconComponent = getIconComponent(name)
  return (
    <div className={clsx(styles.icon, getIconColorClassName(color))}>
      {/* eslint-disable-next-line react-hooks/static-components -- selects one of the static icon components */}
      <IconComponent />
    </div>
  )
}

/// Detects whether the click is handled on a new window or tab, thus we should ignore it on this instance.
function canSoftNavigate(event: React.MouseEvent) {
  return !event.ctrlKey && !event.metaKey && !event.shiftKey && event.button === 0
}

export function getHandlerNavItemClick({linkItem, onSelectLink}: {linkItem: SidebarLink; onSelectLink: (l: SidebarLink) => void}) {
  return (event: React.MouseEvent) => {
    if (canSoftNavigate(event)) {
      onSelectLink(linkItem)
      event.preventDefault()
    }
  }
}

export function ListSidebar({links, selectedLink, onSelectLink}: ListSidebarProps) {
  return (
    <NavList aria-label="Repository views">
      {links.map(linkItem => (
        <NavList.Item
          key={linkItem.id}
          aria-current={selectedLink === linkItem.id ? 'page' : undefined}
          href={`#?q=${encodeURIComponent(linkItem.query)}`}
          onClick={getHandlerNavItemClick({onSelectLink, linkItem})}
        >
          <NavList.LeadingVisual>
            <SidebarLinkIcon name={linkItem.icon} color={linkItem.color} />
          </NavList.LeadingVisual>
          <Truncate title={linkItem.name} maxWidth="100%">
            {linkItem.name}
          </Truncate>
        </NavList.Item>
      ))}
    </NavList>
  )
}

export function ListSidebarCollapsedButton({onSelectLink, ...props}: ListSidebarProps) {
  const [isDialogOpen, showDialog] = useState(false)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const selectedLinkItem = props.links.find(link => link.id === props.selectedLink)
  const listName = selectedLinkItem?.name || 'Search'

  return (
    <>
      <Button
        ref={buttonRef}
        variant="invisible"
        onClick={() => showDialog(true)}
        trailingVisual={TriangleDownIcon}
        aria-describedby="types-collapsed-button-description"
        className={styles.sidebarToggleButton}
      >
        <h1 className={styles.sidebarHeading}>
          <Truncate title={listName} maxWidth="100%">
            {listName}
          </Truncate>
        </h1>
      </Button>
      <span className="sr-only" id="types-collapsed-button-description" aria-live="polite">
        Change the repository type filter
      </span>
      {isDialogOpen && (
        <Dialog className={styles.dialog} onClose={() => showDialog(false)} title="Views" width="small" returnFocusRef={buttonRef}>
          <ListSidebar
            onSelectLink={linkItem => {
              onSelectLink(linkItem)
              showDialog(false)
            }}
            {...props}
          />
        </Dialog>
      )}
    </>
  )
}
