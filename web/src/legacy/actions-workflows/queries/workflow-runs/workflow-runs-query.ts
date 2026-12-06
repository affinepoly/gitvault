// Legacy source: packages/actions-workflows/queries/workflow-runs/workflow-runs-query.ts.
// Changed: the Rails `mainQuery` route loader (workflowRunsQueryDeps/workflowRunsMainQuery) is dropped;
// the search-param helpers are unchanged. Runs are loaded from REST in src/views/actions.
import {workflowRouteParam} from '../../workflow-path'

export interface WorkflowRunsQueryOptions {
  owner: string
  repo: string
  workflow_file_name?: string
  query: string
  page: number
}

interface WorkflowRunsRouteParams {
  owner?: string
  repo?: string
  workflowFileName?: string
  '*'?: string
  workflow_file_name?: string
}

interface WorkflowRunsQueryDepsArgs {
  params: WorkflowRunsRouteParams
  searchParams: URLSearchParams
}

export function resolveWorkflowRunsQueryOptions({
  params,
  searchParams,
}: WorkflowRunsQueryDepsArgs): WorkflowRunsQueryOptions {
  const pageParam = Number(searchParams.get('page'))
  const page = Number.isInteger(pageParam) && pageParam > 0 ? pageParam : 1
  const workflowFileName = workflowRouteParam(params)

  return {
    owner: params.owner ?? '',
    repo: params.repo ?? '',
    workflow_file_name: params.workflow_file_name ?? (workflowFileName || undefined),
    query: searchParams.get('query')?.trim() ?? '',
    page,
  }
}

export function removeWorkflowRunsPageSearchParam(searchParams: URLSearchParams) {
  const next = removeReactToggleSearchParam(searchParams)
  next.delete('page')
  return next
}

export function removeWorkflowRunsQueryAndPageSearchParams(searchParams: URLSearchParams) {
  const next = removeWorkflowRunsPageSearchParam(searchParams)
  next.delete('query')
  return next
}

export function removeReactToggleSearchParam(searchParams: URLSearchParams) {
  const next = new URLSearchParams(searchParams)
  next.delete('react')
  return next
}
