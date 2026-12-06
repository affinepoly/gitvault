// Legacy source: packages/actions-workflows/workflow-path.ts (imports rewritten to local paths, otherwise unchanged).
const WORKFLOW_FILE_BASE_PATH = '.gitvault/workflows/'
const DYNAMIC_WORKFLOW_BASE_PATH = 'dynamic/'

interface WorkflowRouteParams {
  workflowFileName?: string
  '*'?: string
}

interface WorkflowPath {
  path: string
  routePath?: string
}

export function workflowRouteParam({workflowFileName, '*': splat}: WorkflowRouteParams): string {
  return [workflowFileName, splat].filter(Boolean).join('/')
}

export function workflowRoutePath(workflow: string | WorkflowPath): string {
  const workflowPath = typeof workflow === 'string' ? workflow : (workflow.routePath ?? workflow.path)

  if (workflowPath.startsWith(WORKFLOW_FILE_BASE_PATH)) {
    return workflowPath.slice(WORKFLOW_FILE_BASE_PATH.length)
  }

  if (workflowPath.startsWith(DYNAMIC_WORKFLOW_BASE_PATH)) {
    return workflowPath.slice(DYNAMIC_WORKFLOW_BASE_PATH.length)
  }

  return workflowPath
}

export function workflowRouteMatchesPath(routePath: string, workflow: string | WorkflowPath): boolean {
  return workflowRoutePath(routePath) === workflowRoutePath(workflow)
}

export function workflowFilePathFromRoute(routePath: string): string {
  if (!routePath.includes('/')) return `${WORKFLOW_FILE_BASE_PATH}${routePath}`
  if (routePath.startsWith(DYNAMIC_WORKFLOW_BASE_PATH) || routePath.startsWith('required/')) return routePath

  return `${DYNAMIC_WORKFLOW_BASE_PATH}${routePath}`
}

export function workflowRouteHref(
  owner: string,
  repo: string,
  workflow: string | WorkflowPath,
  queryString = '',
): string {
  const encodedWorkflowPath = workflowRoutePath(workflow).split('/').map(encodeURIComponent).join('/')
  return `/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/actions/workflows/${encodedWorkflowPath}${queryString}`
}
