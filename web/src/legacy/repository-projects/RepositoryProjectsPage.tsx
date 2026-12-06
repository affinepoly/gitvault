// Legacy source: packages/repository-projects/pages/RepositoryProjectsPage.tsx.
// Changed: data comes from the caller (`result`, loaded from the REST client by
// src/views/projects/RepositoryProjectsView.tsx) instead of the react-query infinite query over the Rails
// `/{owner}/{repo}/projects` JSON, so there is one page and no "Load more". The issues sidebar layout
// (RepoIssuesPageLayout, FilteredListPageLayout.HeaderActions) is not ported: the non-sidebar branch is kept
// (ProjectsActions heading row + middle pane). "Link a project" (LinkProjectDialog) and "New project"
// (NewProjectForm) are not ported: there is no link or create endpoint, so `viewerCanPush` /
// `newProjectAction` are false / null and those buttons are hidden, as legacy does for read-only viewers.
// `setSearchParams` with `replace` instead of the legacy `preventAutofocus` navigate option.
import {useCallback, useMemo} from 'react'
import {useMatch, useParams, useSearchParams} from 'react-router-dom'

import {getProjectListLoadingState} from './project-list-loading-state'
import {DEFAULT_PROJECT_SORT, isProjectSortValue, type ProjectSortValue} from './project-sort-options'
import {ProjectList} from './ProjectList'
import {ProjectsActions} from './ProjectsActions'
import {ProjectSearchInput} from './ProjectSearchInput'
import {ProjectsTemplatesToggle} from './ProjectsTemplatesToggle'
import styles from './RepositoryProjects.module.css'
import type {Project} from './types'

export interface ProjectsResult {
  projects: Project[]
  openCount: number
  closedCount: number
  showTemplatesIndex: boolean
  viewerCanPush: boolean
}

/** The URL state of the page (`?state=closed&q=&sort=`, `/projects/templates`). */
export function useProjectListParams() {
  const [searchParams] = useSearchParams()
  const state: 'open' | 'closed' = searchParams.get('state') === 'closed' ? 'closed' : 'open'
  const query = searchParams.get('q') ?? ''
  const sortParam = searchParams.get('sort')
  const sort: ProjectSortValue = isProjectSortValue(sortParam) ? sortParam : DEFAULT_PROJECT_SORT
  const isTemplatesView = useMatch('/:owner/:repo/projects/templates') !== null
  return {state, query, sort, isTemplatesView}
}

interface RepositoryProjectsPageProps {
  /** `undefined` while loading. */
  result: ProjectsResult | undefined
  isError: boolean
  onUnlinkProject: (project: Project) => void
}

export function RepositoryProjectsPage({result, isError, onUnlinkProject}: RepositoryProjectsPageProps) {
  const {owner = '', repo = ''} = useParams<{owner: string; repo: string}>()
  const [searchParams, setSearchParams] = useSearchParams()
  const {state, query, sort, isTemplatesView} = useProjectListParams()
  const mode: 'projects' | 'templates' = isTemplatesView ? 'templates' : 'projects'
  const baseProjectsUrl = useMemo(() => `/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/projects`, [owner, repo])

  const handleQueryChange = useCallback(
    (next: string) => {
      const trimmed = next.trim()
      const params = new URLSearchParams(searchParams)
      if (trimmed) {
        params.set('q', trimmed)
      } else {
        params.delete('q')
      }
      setSearchParams(params, {replace: true})
    },
    [searchParams, setSearchParams],
  )

  const handleSortChange = useCallback(
    (next: ProjectSortValue) => {
      const params = new URLSearchParams(searchParams)
      if (next === DEFAULT_PROJECT_SORT) {
        params.delete('sort')
      } else {
        params.set('sort', next)
      }
      setSearchParams(params, {replace: true})
    },
    [searchParams, setSearchParams],
  )

  const projects = result?.projects ?? []
  const templatesToggle = result?.showTemplatesIndex ? (
    // Keyed by mode: both routes render this page in the same outlet slot, so React would keep the
    // uncontrolled SegmentedControl's selection across the switch (legacy remounted across routes).
    <ProjectsTemplatesToggle key={mode} mode={mode} baseUrl={baseProjectsUrl} />
  ) : null
  const viewerCanPush = result?.viewerCanPush ?? false

  const trailingHeaderContent = <div className={styles.headerTrailing}>{templatesToggle}</div>
  const projectsTitle = isTemplatesView ? 'Templates' : 'Projects'

  return (
    <div className={styles.middlePaneWrapper}>
      <ProjectsActions heading={projectsTitle} trailing={trailingHeaderContent} />
      <ProjectSearchInput query={query} onQueryChange={handleQueryChange} />
      {isError ? (
        <p role="alert">Something went wrong loading projects. Please try again.</p>
      ) : (
        <ProjectList
          projects={projects}
          openCount={result?.openCount ?? 0}
          closedCount={result?.closedCount ?? 0}
          hasNextPage={false}
          onLoadMore={() => {}}
          viewerCanPush={viewerCanPush}
          owner={owner}
          repo={repo}
          newProjectAction={null}
          query={query}
          state={state}
          sort={sort}
          onSortChange={handleSortChange}
          loadingState={getProjectListLoadingState({
            isPending: result === undefined,
            isPlaceholderData: false,
            isFetchingNextPage: false,
          })}
          isTemplateView={isTemplatesView}
          onUnlinkProject={onUnlinkProject}
        />
      )}
    </div>
  )
}
