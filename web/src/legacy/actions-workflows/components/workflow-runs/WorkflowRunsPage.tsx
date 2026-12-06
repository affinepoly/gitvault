// Legacy source: packages/actions-workflows/components/workflow-runs/WorkflowRunsPage.tsx.
// Changed: imports rewritten; `workflowRunsQueryKey` replaced by `onRunsChanged` (reload after
// cancel/delete); hpc attributes dropped.
import type {FilterRef} from './WorkflowRunsFilter'
import {FilteredListPageLayout} from '../../../layout-primitives/FilteredListPageLayout/FilteredListPageLayout'
import type {WorkflowRun} from '../../workflow-runs-route'
import {useAnalytics} from '../../shims/use-analytics'
import {Pagination} from '@primer/react'
import {useCallback, useEffect, useId, useLayoutEffect, useRef} from 'react'
import {useWorkflowRunsSearch} from '../../hooks/workflow-runs/use-workflow-runs-search'
import {DeepPaginationTip} from './DeepPaginationTip'
import {WorkflowRunsFilter} from './WorkflowRunsFilter'
import {WorkflowRunsList} from './WorkflowRunsList'

// Page # to start showing ProTip
const DEEP_PAGINATION_TIP_PAGE = 10

interface WorkflowRunsPageProps {
  owner: string
  repo: string
  onRunsChanged: () => void
  resultsLabel?: string
  workflowRuns?: WorkflowRun[]
  totalPages?: number
  totalCount?: number
  countIsCapped?: boolean
  pageLimitReached?: boolean
  loading?: boolean
  selectedWorkflow?: boolean
  workflowRunActionsEnabled?: boolean
}

export function WorkflowRunsPage({
  owner,
  repo,
  onRunsChanged,
  resultsLabel = 'Workflow runs',
  workflowRuns,
  totalPages = 0,
  totalCount = 0,
  countIsCapped = false,
  pageLimitReached = false,
  loading = false,
  selectedWorkflow = false,
  workflowRunActionsEnabled = true,
}: WorkflowRunsPageProps) {
  const {query, page, filterValue, handleChange, handleSubmit, updatePage, pageHref} = useWorkflowRunsSearch()
  const resultsRef = useRef<HTMLDivElement>(null)
  const focusAfterPaginationRef = useRef(false)
  const filterRef = useRef<FilterRef>(null)
  const proTipId = useId()
  const pageLimitHeadingId = useId()
  const {sendAnalyticsEvent} = useAnalytics({optional: true})

  const showDeepPaginationTip = !pageLimitReached && page >= DEEP_PAGINATION_TIP_PAGE && (workflowRuns?.length ?? 0) > 0

  const handleNarrowWithCreatedFilter = useCallback(() => {
    sendAnalyticsEvent('analytics.click', undefined, {
      category: 'ACTIONS_WORKFLOWS',
      action: 'workflow_runs.deep_pagination_tip_narrow',
      label: 'ref_cta:deep_pagination_tip_narrow;ref_loc:actions_workflow_runs',
    })
    // Remove leading space if `filterValue` is empty and remove trailing space if present in filterValue to avoid double spacing
    const queryWithCreatedFilter = filterValue ? `${filterValue.trimEnd()} created:` : 'created:'
    filterRef.current?.setValueAndOpenSuggestions(queryWithCreatedFilter)
  }, [filterValue, sendAnalyticsEvent])

  useLayoutEffect(() => {
    if (!pageLimitReached || !focusAfterPaginationRef.current) return

    focusAfterPaginationRef.current = false
    document.getElementById(pageLimitHeadingId)?.focus()
  }, [pageLimitHeadingId, pageLimitReached])

  // `page` is a dependency so a cached page, which never flips `loading`, still moves focus.
  useEffect(() => {
    // eslint-disable-next-line react-you-might-not-need-an-effect/no-event-handler
    if (loading || !focusAfterPaginationRef.current) return

    focusAfterPaginationRef.current = false
    resultsRef.current?.focus()
  }, [loading, page])

  // Don't steal focus from the filter input if the query changes before the page settles.
  useEffect(() => {
    focusAfterPaginationRef.current = false
  }, [query])

  return (
    <>
      <FilteredListPageLayout.FilterBar aria-label="Filter workflow runs">
        <WorkflowRunsFilter
          owner={owner}
          repo={repo}
          filterValue={filterValue}
          onChange={handleChange}
          onSubmit={handleSubmit}
          ref={filterRef}
          aria-describedby={showDeepPaginationTip ? proTipId : undefined}
        />
      </FilteredListPageLayout.FilterBar>
      <FilteredListPageLayout.Results aria-label={resultsLabel}>
        <div ref={resultsRef} role="group" aria-label={`${resultsLabel} results`} tabIndex={-1}>
          <WorkflowRunsList
            accessibleName={resultsLabel}
            allRunsPath={`/${owner}/${repo}/actions`}
            query={query}
            onRunsChanged={onRunsChanged}
            selectedWorkflow={selectedWorkflow}
            totalCount={totalCount}
            countIsCapped={countIsCapped}
            pageLimitReached={pageLimitReached}
            pageLimitHeadingId={pageLimitHeadingId}
            workflowRuns={workflowRuns ?? []}
            loading={loading}
            actionsEnabled={workflowRunActionsEnabled}
          />
          {!pageLimitReached && totalPages > 1 && (
            <div className="d-flex flex-justify-center mt-4">
              <Pagination
                currentPage={page}
                pageCount={totalPages}
                hrefBuilder={pageHref}
                onPageChange={(event, nextPage) => {
                  // Let modified and middle clicks fall through to the browser.
                  // eslint-disable-next-line @gitvault-ui/ui-commands/no-manual-shortcut-logic
                  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) return

                  event.preventDefault()
                  focusAfterPaginationRef.current = true
                  updatePage(nextPage)
                }}
              />
            </div>
          )}

          {showDeepPaginationTip && <DeepPaginationTip id={proTipId} onNarrow={handleNarrowWithCreatedFilter} />}
        </div>
      </FilteredListPageLayout.Results>
    </>
  )
}
