/**
 * Legacy source: packages/actions-run-jobs-list/types.ts (missing from the dump; reconstructed from
 * the fields ActionsRunJobsList, JobStatusFilter and StatusIcon read). The props were rendered by
 * Rails (`Actions::WorkflowRuns::NavigationComponent`); src/views/actions builds them from REST jobs.
 */
export type CheckRunStatus = 'queued' | 'in_progress' | 'completed' | 'waiting' | 'pending' | 'requested'

export type CheckRunConclusion =
  | 'success'
  | 'failure'
  | 'neutral'
  | 'cancelled'
  | 'skipped'
  | 'timed_out'
  | 'action_required'
  | 'stale'
  | 'startup_failure'
  | null

export type JobStatusFilterValue =
  | 'all'
  | 'queued'
  | 'in_progress'
  | 'completed'
  | 'action_required'
  | 'success'
  | 'failure'
  | 'cancelled'
  | 'skipped'
  | 'timed_out'

export interface CheckRunData {
  id: number
  jobId?: number
  displayName: string
  href: string
  status: CheckRunStatus
  conclusion: CheckRunConclusion
  showRerunButton?: boolean
  rerunDialogId?: string
}

export interface JobGroup {
  name: string
  nonNested?: {jobs: CheckRunData[]}
  nested?: {status: CheckRunStatus; conclusion: CheckRunConclusion; jobs: CheckRunData[]}
}

export interface ActionsRunJobsListProps {
  summaryHref: string
  summarySelected: boolean
  jobGroups: JobGroup[]
  selectedJobId: number | null
  showRunDetails: boolean
  usageHref?: string
  usageSelected?: boolean
  workflowFileHref?: string
  workflowFileSelected?: boolean
  agenticWorkflowFileHref?: string
  agenticWorkflowFileSelected?: boolean
  lockfileHref?: string
  lockfileSelected?: boolean
  usageHotkey?: string
  workflowFileHotkey?: string
  viewingCurrent: boolean
  liveUpdateChannel?: string
  liveUpdateUrl?: string
  jobGroupsFetchUrl?: string
  /** Added: re-run one job (legacy opened a Rails dialog by `rerunDialogId`). */
  onRerunJob?: (jobId: number) => void
}
