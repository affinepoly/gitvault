// Legacy source: packages/actions-workflows/hooks/workflow-runs/use-workflow-runs-search.ts (imports rewritten;
// react-router has no `preventAutofocus` option, the shell moves focus only on path changes).
import type {FilterQuery} from '../../components/workflow-runs/WorkflowRunsFilter'
import {useSearchParams} from '../../../shims/react-router'
import {useSyncedState} from '../../../use-synced-state/use-synced-state'
import {useCallback} from 'react'
import {
  removeReactToggleSearchParam,
  removeWorkflowRunsPageSearchParam,
  resolveWorkflowRunsQueryOptions,
} from '../../queries/workflow-runs/workflow-runs-query'

export function updateWorkflowRunsSearchParams(current: URLSearchParams, query: string) {
  const next = removeWorkflowRunsPageSearchParam(current)
  const normalizedQuery = query.trim()

  if (normalizedQuery) {
    next.set('query', normalizedQuery)
  } else {
    next.delete('query')
  }

  return next
}

export function updateWorkflowRunsPageSearchParams(current: URLSearchParams, page: number) {
  const next = removeReactToggleSearchParam(current)

  if (Number.isInteger(page) && page > 1) {
    next.set('page', String(page))
  } else {
    next.delete('page')
  }

  return next
}

export function useWorkflowRunsSearch() {
  const [searchParams, setSearchParams] = useSearchParams()
  const {query, page} = resolveWorkflowRunsQueryOptions({params: {}, searchParams})
  const [filterValue, setFilterValue] = useSyncedState(query)

  const updateQuery = useCallback(
    (nextQuery: string) => {
      // Focus should stay in the filter input while typing, not jump to the page title.
      setSearchParams(current => updateWorkflowRunsSearchParams(current, nextQuery))
    },
    [setSearchParams],
  )

  const updatePage = useCallback(
    (nextPage: number) => {
      // WorkflowRunsPage moves focus once the new page loads, so don't also focus the title.
      setSearchParams(current => updateWorkflowRunsPageSearchParams(current, nextPage))
    },
    [setSearchParams],
  )
  const pageHref = useCallback(
    (nextPage: number) => {
      const next = updateWorkflowRunsPageSearchParams(searchParams, nextPage).toString()
      return next ? `?${next}` : '?'
    },
    [searchParams],
  )
  const filterHref = useCallback(
    (nextQuery: string) => {
      const next = updateWorkflowRunsSearchParams(searchParams, nextQuery).toString()
      return next ? `?${next}` : '?'
    },
    [searchParams],
  )

  const handleChange = useCallback(
    (value: string) => {
      setFilterValue(value)
      if (!value.trim() && query) updateQuery('')
    },
    [query, setFilterValue, updateQuery],
  )

  const handleSubmit = useCallback((filterQuery: FilterQuery) => updateQuery(filterQuery.raw), [updateQuery])

  return {query, page, filterValue, handleChange, handleSubmit, updatePage, pageHref, filterHref}
}
