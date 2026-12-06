// Legacy sources: packages/memex/src/client/components/view-navigation.tsx (ViewNavigationInner,
// ViewNavigationTab) and view-tab.tsx (ViewTab, ViewTypeIcon); CSS modules copied unchanged.
// Changed: read-only: no drag-and-drop reordering, rename input, view options menu, dirty indicator or
// "New view" menu (no view update endpoints). Tabs are hash links (`href`) built by the caller.
import {ProjectIcon, ProjectRoadmapIcon, TableIcon, TriangleDownIcon, type Icon} from '@primer/octicons-react'
import {clsx} from 'clsx'

import {TabNav} from './view-tab-nav'
import styles from './view-navigation.module.css'
import tabStyles from './view-tab.module.css'

export interface NavigationView {
  number: number
  name: string
  layout: string
}

/** Legacy `getIcon(viewType)`: table, board (ProjectIcon) or roadmap. */
function layoutIcon(layout: string): Icon {
  if (layout === 'board') return ProjectIcon
  if (layout === 'roadmap') return ProjectRoadmapIcon
  return TableIcon
}

function ViewTypeIcon({selected, layout}: {selected?: boolean; layout: string}) {
  const IconComponent = layoutIcon(layout)
  return <IconComponent className={clsx(tabStyles.viewTypeIcon, selected && tabStyles.selectedViewTypeIcon)} />
}

function ViewTab({view, selected}: {view: NavigationView; selected: boolean}) {
  return (
    <div className={clsx({selected}, tabStyles.ViewTabContainer)}>
      <div>
        <ViewTypeIcon selected={selected} layout={view.layout} />
      </div>
      <div className={tabStyles.nonEditable}>
        <span className={clsx(tabStyles.viewNameText, selected && tabStyles.selectedViewNameText)}>{view.name}</span>
      </div>
      {selected ? (
        <div className={tabStyles.viewOptionsPlaceholder} aria-hidden="true">
          <TriangleDownIcon />
        </div>
      ) : null}
    </div>
  )
}

export function ViewNavigation({
  views,
  selectedNumber,
  hrefFor,
  projectViewId,
}: {
  views: NavigationView[]
  selectedNumber: number
  hrefFor: (view: NavigationView) => string
  projectViewId: string
}) {
  return (
    <div className={styles.ViewNavigationContainer}>
      <div className={styles.tabsContainer}>
        <TabNav aria-label="Select view" className={styles.viewTabNav}>
          {views.map(view => {
            const selected = view.number === selectedNumber
            return (
              <TabNav.Link
                key={view.number}
                className={clsx(styles.viewTabLink, selected && styles.selectedTabLink)}
                selected={selected}
                aria-controls={selected ? projectViewId : undefined}
                href={hrefFor(view)}
                title={view.name}
              >
                <ViewTab view={view} selected={selected} />
              </TabNav.Link>
            )
          })}
        </TabNav>
      </div>
    </div>
  )
}
