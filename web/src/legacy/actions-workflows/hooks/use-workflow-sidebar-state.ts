// Legacy source: packages/actions-workflows/hooks/use-workflow-sidebar-state.ts (imports rewritten to local paths, otherwise unchanged).
import {useCallback, useMemo, useState} from 'react'
import type {Workflow} from '../views/models'
import {useWorkflowPagination} from './use-workflow-pagination'
import {useWorkflowSearchAnnouncement} from './use-workflow-search-announcement'

export type WorkflowSidebarSortMode =
  | 'name-ascending'
  | 'name-descending'
  | 'last-run-descending'
  | 'last-run-ascending'

interface UseWorkflowSidebarStateArgs {
  initialWorkflows: Workflow[]
  totalCount: number
  owner: string
  repo: string
}

export interface WorkflowSidebarState {
  filteredAndSortedWorkflows: Workflow[]
  searchMode: boolean
  onSearchModeChange: (searchMode: boolean) => void
  searchFilter: string
  onFilterChange: (value: string, announcementElement: HTMLElement) => void
  sortMode: WorkflowSidebarSortMode
  onSortModeChange: (mode: WorkflowSidebarSortMode) => void
  hasMore: boolean
  loading: boolean
  loadError: boolean
  loadMore: (announcementElement: HTMLElement) => Promise<{loadedFinalPage: boolean}>
}

function filterWorkflowsByName(workflows: Workflow[], filter: string): Workflow[] {
  if (!filter) return workflows
  const normalizedFilter = filter.toLowerCase()
  return workflows.filter(workflow => workflow.name.toLowerCase().includes(normalizedFilter))
}

function sortWorkflows(workflows: Workflow[], sortMode: WorkflowSidebarSortMode): Workflow[] {
  switch (sortMode) {
    case 'name-ascending':
      return [...workflows].sort((a, b) => a.name.localeCompare(b.name))
    case 'name-descending':
      return [...workflows].sort((a, b) => b.name.localeCompare(a.name))
    case 'last-run-ascending':
      return [...workflows].reverse()
    case 'last-run-descending':
      return workflows
  }
}

export function useWorkflowSidebarState({
  initialWorkflows,
  totalCount,
  owner,
  repo,
}: UseWorkflowSidebarStateArgs): WorkflowSidebarState {
  const [searchMode, setSearchMode] = useState(false)
  const [searchFilter, setSearchFilter] = useState('')
  const [sortMode, setSortMode] = useState<WorkflowSidebarSortMode>('last-run-descending')
  const {workflows, hasMore, loading, loadError, loadMore} = useWorkflowPagination({
    initialWorkflows,
    totalCount,
    owner,
    repo,
  })
  const filteredWorkflows = useMemo(() => filterWorkflowsByName(workflows, searchFilter), [searchFilter, workflows])
  const filteredAndSortedWorkflows = useMemo(
    () => sortWorkflows(filteredWorkflows, sortMode),
    [filteredWorkflows, sortMode],
  )

  const setSearchAnnouncementElement = useWorkflowSearchAnnouncement(searchFilter, filteredWorkflows.length)

  const updateSearchFilter = useCallback(
    (value: string, announcementElement: HTMLElement) => {
      setSearchAnnouncementElement(announcementElement)
      setSearchFilter(value)
    },
    [setSearchAnnouncementElement],
  )

  return useMemo(
    () => ({
      filteredAndSortedWorkflows,
      searchMode,
      onSearchModeChange: setSearchMode,
      searchFilter,
      onFilterChange: updateSearchFilter,
      sortMode,
      onSortModeChange: setSortMode,
      hasMore,
      loading,
      loadError,
      loadMore,
    }),
    [
      filteredAndSortedWorkflows,
      searchMode,
      searchFilter,
      updateSearchFilter,
      sortMode,
      hasMore,
      loading,
      loadError,
      loadMore,
    ],
  )
}
