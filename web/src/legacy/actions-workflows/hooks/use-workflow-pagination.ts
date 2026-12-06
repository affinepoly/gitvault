/**
 * Legacy source: packages/actions-workflows/hooks/use-workflow-pagination.ts.
 * Changed: pages come from `GET /repos/{o}/{r}/actions/workflows?page=` (REST, 100 per page)
 * instead of the Rails `_layout` payload; react-query's infinite query is replaced by local state.
 */
import {useCallback, useMemo, useRef, useState} from 'react'
import {announce} from '../../shims/aria-live'
import {useApi} from '../../../app/ApiContext'
import {listWorkflows} from '../../../api/actions'
import type {Workflow} from '../views/models'

export const WORKFLOWS_PER_PAGE = 100

interface UseWorkflowPaginationArgs {
  initialWorkflows: Workflow[]
  totalCount: number
  owner: string
  repo: string
}

interface WorkflowPaginationState {
  workflows: Workflow[]
  hasMore: boolean
  loading: boolean
  loadError: boolean
  loadMore: (announcementElement: HTMLElement) => Promise<LoadMoreResult>
}

interface LoadMoreResult {
  loadedFinalPage: boolean
}

export function useWorkflowPagination({
  initialWorkflows,
  totalCount,
  owner,
  repo,
}: UseWorkflowPaginationArgs): WorkflowPaginationState {
  const {api} = useApi()
  const loadMorePendingRef = useRef(false)
  const [pages, setPages] = useState<{key: Workflow[]; pages: Workflow[][]}>({key: initialWorkflows, pages: []})
  const [loading, setLoading] = useState(false)
  const [loadError, setLoadError] = useState(false)
  // Extra pages belong to one initial list; a refreshed first page starts over.
  const extra = useMemo(() => (pages.key === initialWorkflows ? pages.pages : []), [initialWorkflows, pages])

  const workflows = useMemo(() => [...initialWorkflows, ...extra.flat()], [extra, initialWorkflows])
  const hasMore = workflows.length < totalCount

  const loadMore = useCallback(
    async (announcementElement: HTMLElement) => {
      if (!hasMore) return {loadedFinalPage: false}
      if (loadMorePendingRef.current) return {loadedFinalPage: false}

      loadMorePendingRef.current = true
      setLoading(true)
      announce('Loading workflows…', {element: announcementElement})
      try {
        const nextPage = 2 + extra.length
        const result = await listWorkflows(api, owner, repo, nextPage, WORKFLOWS_PER_PAGE)
        const page = result.workflows.map(w => ({id: w.id, name: w.name, path: w.path, state: w.state}))
        setPages({key: initialWorkflows, pages: [...extra, page]})
        setLoadError(false)
        return {loadedFinalPage: workflows.length + page.length >= totalCount}
      } catch {
        setLoadError(true)
        announce('Could not load workflows. Try again.', {element: announcementElement})
        return {loadedFinalPage: false}
      } finally {
        loadMorePendingRef.current = false
        setLoading(false)
      }
    },
    [api, extra, hasMore, initialWorkflows, owner, repo, totalCount, workflows.length],
  )

  return useMemo(
    () => ({workflows, hasMore, loading, loadError, loadMore}),
    [hasMore, loadError, loading, loadMore, workflows],
  )
}
