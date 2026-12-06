/**
 * Legacy source: `@gitvault-ui/dotcom-schema/types/actions/v1/workflow_runs_route` (generated
 * protobuf types, not in the dump). Reconstructed from the fields the ported components read;
 * enums keep the generated names. `timestampDate` stands in for `@gitvault-ui/dotcom-schema/protobuf`.
 * The view model is built from the REST run in src/views/actions/map.ts.
 */
export enum WorkflowRunStatus {
  UNSPECIFIED = 0,
  REQUESTED = 1,
  PENDING = 2,
  WAITING = 3,
  QUEUED = 4,
  IN_PROGRESS = 5,
  COMPLETED = 6,
}

export enum WorkflowRunConclusion {
  UNSPECIFIED = 0,
  NEUTRAL = 1,
  SUCCESS = 2,
  FAILURE = 3,
  CANCELLED = 4,
  ACTION_REQUIRED = 5,
  TIMED_OUT = 6,
  SKIPPED = 7,
  STALE = 8,
  STARTUP_FAILURE = 9,
}

export enum WorkflowRunActorType {
  UNSPECIFIED = 0,
  USER = 1,
  BOT = 2,
  AI = 3,
  MANNEQUIN = 4,
}

export enum WorkflowRunTimingKind {
  UNSPECIFIED = 0,
  DURATION = 1,
  IN_PROGRESS = 2,
  DURATION_DETAILS = 3,
}

export interface Timestamp {
  seconds: bigint
  nanos: number
}

export function timestampDate(t: Timestamp): Date {
  return new Date(Number(t.seconds) * 1000 + Math.floor(t.nanos / 1e6))
}

export interface WorkflowRun {
  id: bigint
  runNumber: number
  name: string
  title: string
  titleHtml?: string
  workflowName: string
  runUrl: string
  isDisruptive?: boolean
  state?: {status: WorkflowRunStatus; conclusion: WorkflowRunConclusion}
  description?: {
    primaryText?: string
    linkText?: string
    linkUrl?: string
    action?: string
    showActor?: boolean
    actorName?: string
    actorUrl?: string
    actorType?: WorkflowRunActorType
    showSpammyLabel?: boolean
  }
  branch?: {name: string; title: string; url: string}
  createdAt?: {timestamp?: Timestamp; isToday: boolean; isCurrentYear: boolean}
  timing?: {kind: WorkflowRunTimingKind; text: string; detailsUrl?: string}
  actions?: {
    cancelUrl?: string
    workflowFileUrl?: string
    deleteUrl?: string
    deleteWarningUrl?: string
    stafftoolsUrl?: string
    stafftoolsLabel?: string
    pullRequestUrl?: string
    pullRequestLabel?: string
  }
}

export interface ActionsPageHeader {
  title: string
  descriptionText?: string
  descriptionLinkText?: string
  descriptionLinkUrl?: string
  workflowId?: bigint
  workflowActive?: boolean
  requiredByRuleset?: boolean
}
