// Legacy source: packages/repository-projects/components/projects/ProjectList.tsx.
// Changed: unlinking is a caller callback (`onUnlinkProject`, the page calls the REST client) instead of the
// react-query mutation + toast; the Copy / Copy as template dialogs (CopyProjectDialog, Rails `/copy`) are
// not ported, so `onCopyProject` / `onCopyAsTemplate` are caller callbacks too (the page hides those items);
// analytics and hpc attributes dropped; list-view imports point at the local port.
import {ProjectTemplateIcon, TableIcon} from '@primer/octicons-react'
import {Button, Spinner, VisuallyHidden} from '@primer/react'
import {Blankslate} from '@primer/react/experimental'
import {useCallback} from 'react'

import {testIdProps} from '../shims/test-id-props'
import {ListView} from '../list-view/ListView/ListView'
import {ListViewMetadata} from '../list-view/ListView/Metadata'
import {OpenClosedProjects} from './OpenClosedProjects'
import type {ProjectListLoadingState} from './project-list-loading-state'
import type {ProjectSortValue} from './project-sort-options'
import {ProjectRow} from './ProjectRow'
import {ProjectSortMenu} from './ProjectSortMenu'
import styles from './RepositoryProjects.module.css'
import type {NewProjectAction, Project} from './types'
import {useConfirmUnlinkProject} from './use-confirm-unlink-project'

interface ProjectListProps {
  projects: Project[]
  openCount: number
  closedCount: number
  hasNextPage: boolean
  onLoadMore: () => void
  viewerCanPush: boolean
  /** Repo owner login, used as the form action prefix for the "New project" CTA. */
  owner: string
  /** Repo name, used as the form action prefix for the "New project" CTA. */
  repo: string
  /**
   * Hidden-field bundle for the "New project" CTA. `null` when the viewer can't
   * create a project here — the CTA is hidden in that case.
   */
  newProjectAction: NewProjectAction | null
  query: string
  /** The current open/closed filter state, used to tailor the empty-state copy. */
  state: 'open' | 'closed'
  sort: ProjectSortValue
  onSortChange: (value: ProjectSortValue) => void
  loadingState?: ProjectListLoadingState
  /** When true, the list is showing the templates view; affects blankslate copy and icon. */
  isTemplateView?: boolean
  /** Unlink after the viewer confirmed. */
  onUnlinkProject: (project: Project) => void
  onCopyProject?: (project: Project) => void
  onCopyAsTemplate?: (project: Project) => void
}

const noop = () => {}

export function ProjectList({
  projects,
  openCount,
  closedCount,
  hasNextPage,
  onLoadMore,
  viewerCanPush,
  newProjectAction,
  query,
  state,
  sort,
  onSortChange,
  loadingState = 'ready',
  isTemplateView = false,
  onUnlinkProject,
  onCopyProject = noop,
  onCopyAsTemplate = noop,
}: ProjectListProps) {
  const listItemsHeader = (
    <ListViewMetadata sectionFilters={<OpenClosedProjects openCount={openCount} closedCount={closedCount} />}>
      <ProjectSortMenu sort={sort} onSortChange={onSortChange} />
    </ListViewMetadata>
  )

  const {confirmUnlinkProject} = useConfirmUnlinkProject()
  const handleUnlinkProject = useCallback(
    async (project: Project) => {
      const confirmed = await confirmUnlinkProject(project)
      if (!confirmed) return
      onUnlinkProject(project)
    },
    [confirmUnlinkProject, onUnlinkProject],
  )

  const projectRows =
    projects.length > 0
      ? projects.map(project => (
          <ProjectRow
            key={project.id}
            project={project}
            onCopyProject={onCopyProject}
            onCopyAsTemplate={onCopyAsTemplate}
            onUnlinkProject={p => void handleUnlinkProject(p)}
          />
        ))
      : null

  const renderEmptyState = () => {
    const hasActiveQuery = query.trim().length > 0
    if (hasActiveQuery) {
      return <NoMatchingProjectsBlankslate isTemplateView={isTemplateView} />
    }
    return isTemplateView ? (
      <EmptyRepoTemplatesBlankslate viewerCanPush={viewerCanPush} state={state} />
    ) : (
      <EmptyRepoProjectsBlankslate viewerCanPush={viewerCanPush} newProjectAction={newProjectAction} state={state} />
    )
  }

  // Announce results only once rows are stable on screen; stay silent while first-paint
  // loading or a query-change refetch is swapping the list out from under the user.
  const showResultsAnnouncement = loadingState === 'ready' || loadingState === 'loadingMore'
  const liveRegionMessage = showResultsAnnouncement
    ? buildResultsAnnouncement(projects.length, query, isTemplateView, state)
    : ''

  return (
    <>
      <VisuallyHidden role="status" aria-live="polite" aria-atomic="true">
        {liveRegionMessage}
      </VisuallyHidden>
      <div className={styles.projectListWrapper} {...testIdProps('project-list-wrapper')}>
        <ListView
          {...testIdProps('repository-project-list-view')}
          title="Repository projects"
          metadata={listItemsHeader}
          titleHeaderTag="h2"
          singularUnits="project"
          pluralUnits="projects"
          as={projects.length > 0 ? 'ul' : 'div'}
          role={projects.length > 0 ? 'list' : 'status'}
        >
          {projectRows}
        </ListView>
        {loadingState === 'loading' ? (
          <div className={styles.loadingContainer} role="status" aria-label="Loading projects">
            <Spinner size="large" />
          </div>
        ) : (
          projects.length === 0 && renderEmptyState()
        )}
      </div>
      {hasNextPage && (
        <div className={styles.loadMoreButtonWrapper}>
          <Button
            variant="invisible"
            onClick={onLoadMore}
            className={styles.loadMoreButton}
            data-testid="load-more-projects-button"
            loading={loadingState === 'loadingMore'}
          >
            Load more projects
          </Button>
        </div>
      )}
    </>
  )
}

function buildResultsAnnouncement(
  count: number,
  query: string,
  isTemplateView: boolean,
  state: 'open' | 'closed',
): string {
  const noun = isTemplateView ? 'template' : 'project'
  const plural = isTemplateView ? 'templates' : 'projects'
  const trimmedQuery = query.trim()
  if (count === 0) {
    if (trimmedQuery.length > 0) {
      return `No ${plural} matched “${trimmedQuery}”`
    }
    // Mirror the visible blankslate heading so AT users hear the same thing.
    if (state === 'closed') {
      return isTemplateView ? `No closed project ${plural}` : `No closed ${plural}`
    }
    return isTemplateView ? `No project ${plural}` : `No ${plural} found`
  }
  if (count === 1) {
    return `1 ${noun}`
  }
  return `${count} ${plural}`
}

function NoMatchingProjectsBlankslate({isTemplateView}: {isTemplateView: boolean}) {
  const Icon = isTemplateView ? ProjectTemplateIcon : TableIcon
  const label = isTemplateView ? 'project templates' : 'projects'
  return (
    <div className={styles.emptyState}>
      <Blankslate>
        <Blankslate.Visual>
          <Icon size="medium" />
        </Blankslate.Visual>
        <Blankslate.Heading>No {label} matched your search</Blankslate.Heading>
        <Blankslate.Description>
          Try a different search term or clear the search to see all {label}.
        </Blankslate.Description>
      </Blankslate>
    </div>
  )
}

interface EmptyRepoProjectsBlankslateProps {
  viewerCanPush: boolean
  newProjectAction: NewProjectAction | null
  state: 'open' | 'closed'
}

/**
 * The closed branch suppresses the "New project" CTA: filter-driven emptiness should
 * not look like a brand-new repo prompting the viewer to create a project.
 * (No project creation endpoint yet, so the CTA is never shown here.)
 */
function EmptyRepoProjectsBlankslate({viewerCanPush, state}: EmptyRepoProjectsBlankslateProps) {
  if (state === 'closed') {
    return (
      <div className={styles.emptyState}>
        <Blankslate>
          <Blankslate.Visual>
            <TableIcon size="medium" />
          </Blankslate.Visual>
          <Blankslate.Heading>No closed projects</Blankslate.Heading>
        </Blankslate>
      </div>
    )
  }

  return (
    <div className={styles.emptyState}>
      <Blankslate>
        <Blankslate.Visual>
          <TableIcon size="medium" />
        </Blankslate.Visual>
        <Blankslate.Heading>No projects found</Blankslate.Heading>
        <Blankslate.Description>
          {viewerCanPush
            ? 'There are no projects linked to this repository yet.'
            : 'There are no projects linked to this repository.'}
        </Blankslate.Description>
      </Blankslate>
    </div>
  )
}

interface EmptyRepoTemplatesBlankslateProps {
  viewerCanPush: boolean
  state: 'open' | 'closed'
}

function EmptyRepoTemplatesBlankslate({viewerCanPush, state}: EmptyRepoTemplatesBlankslateProps) {
  if (state === 'closed') {
    return (
      <div className={styles.emptyState}>
        <Blankslate>
          <Blankslate.Visual>
            <ProjectTemplateIcon size="medium" />
          </Blankslate.Visual>
          <Blankslate.Heading>No closed project templates</Blankslate.Heading>
        </Blankslate>
      </div>
    )
  }

  return (
    <div className={styles.emptyState}>
      <Blankslate>
        <Blankslate.Visual>
          <ProjectTemplateIcon size="medium" />
        </Blankslate.Visual>
        <Blankslate.Heading>
          {viewerCanPush ? 'Provide quick access to relevant project templates' : 'No project templates'}
        </Blankslate.Heading>
        {viewerCanPush && (
          <Blankslate.Description>
            Add project templates from your organization to view them here.
          </Blankslate.Description>
        )}
      </Blankslate>
    </div>
  )
}
