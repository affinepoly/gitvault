// Legacy source: packages/repository-projects/components/projects/OpenClosedProjects.tsx.
// Changed: hash-routing hrefs (`#/...`); `useIsPlatform` replaced by a userAgent check; the SSR
// `isBrowser` guard dropped (client-only app); list-view import points at the local port.
import {clsx} from 'clsx'
import {useCallback, useMemo} from 'react'
import {useMatch, useNavigate, useParams, useSearchParams} from 'react-router-dom'

import {ListViewSectionFilterLink} from '../list-view/ListView/SectionFilterLink'
import styles from './RepositoryProjects.module.css'

interface OpenClosedProjectsProps {
  openCount: number
  closedCount: number
}

const isMac = () => typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.userAgent)

export function OpenClosedProjects({openCount, closedCount}: OpenClosedProjectsProps) {
  const [searchParams] = useSearchParams()
  const stateParam = searchParams.get('state')
  const navigate = useNavigate()

  const {owner = '', repo = ''} = useParams<{owner: string; repo: string}>()
  const isTemplatesView = useMatch('/:owner/:repo/projects/templates') !== null
  const basePath = useMemo(
    () => `/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/projects${isTemplatesView ? '/templates' : ''}`,
    [owner, repo, isTemplatesView],
  )

  const onClick = useCallback(
    (event: React.MouseEvent<HTMLAnchorElement>, isOpen: boolean) => {
      const isMetaKey = isMac() ? event.metaKey : event.ctrlKey
      if (isMetaKey) {
        return
      }

      event.preventDefault()
      const params = new URLSearchParams(searchParams)
      if (isOpen) {
        params.delete('state')
      } else {
        params.set('state', 'closed')
      }
      const paramString = params.toString()
      const href = paramString ? `${basePath}?${paramString}` : basePath
      void navigate(href)
    },
    [basePath, navigate, searchParams],
  )

  const openHrefUrl = `#${basePath}`
  const closedHrefUrl = `#${basePath}?state=closed`

  return (
    <div>
      <ul className={`list-style-none ${clsx(styles.tabsContainer)}`} aria-label="Filter projects by state">
        <li key="section-filter-0">
          <ListViewSectionFilterLink
            key="open"
            title="Open"
            isSelected={stateParam !== 'closed'}
            count={openCount.toLocaleString()}
            href={openHrefUrl}
            onClick={e => onClick(e, true)}
            data-testid="open-projects-tab"
          />
        </li>
        <li key="section-filter-1">
          <ListViewSectionFilterLink
            key="closed"
            title="Closed"
            isSelected={stateParam === 'closed'}
            count={closedCount.toLocaleString()}
            href={closedHrefUrl}
            onClick={e => onClick(e, false)}
            data-testid="closed-projects-tab"
          />
        </li>
      </ul>
    </div>
  )
}
