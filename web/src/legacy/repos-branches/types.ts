// Reconstructed: the legacy packages/repos-branches/types.ts did not survive in the dump.
// Shapes are inferred from how the legacy components use them; fields we cannot fill from the
// REST API (rulesets, deletion/rename state, merge queue, status checks) stay optional.

export type BranchPageType = 'overview' | 'yours' | 'active' | 'stale' | 'all'

export interface BranchPage {
  type: BranchPageType
  title: string
  href: string
  onlyShowForPushUsers?: boolean
}

export interface Author {
  login: string
  name: string
  /** Profile route; empty when the commit author is not linked to an account. */
  path: string
  avatarUrl: string
}

export interface Branch {
  name: string
  isDefault: boolean
  /** Route of the branch tree (legacy: absolute URL). */
  path: string
  /** Head commit sha. */
  oid: string
  rulesetsPath?: string
  protectedByBranchProtections: boolean
  /** Date of the head commit; empty when it could not be loaded. */
  authoredDate: string
  author?: Author
  deletedAt?: string
  deleteable: boolean
  deleteProtected: boolean
  renameable: boolean
  isBeingRenamed: boolean
  mergeQueueEnabled?: boolean
}

export type PullRequestStatus = 'OPEN' | 'CLOSED' | 'MERGED' | 'DRAFT'

export interface PullRequest {
  number: number
  permalink: string
  state: 'open' | 'closed'
  reviewableState?: 'draft' | 'ready'
  merged: boolean
}

export interface BranchMetadata {
  oid?: string
  author?: Author
  /** [ahead, behind] relative to the default branch. */
  aheadBehind?: [number, number]
  maxDiverged?: number
  statusCheckRollup?: unknown
  pullRequest?: PullRequest
  mergeQueue?: {path: string; count: number}
}

export interface PullRequestConfig {
  enabled: boolean
  canCreate: boolean
}
