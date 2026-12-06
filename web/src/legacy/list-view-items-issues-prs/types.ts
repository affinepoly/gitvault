/**
 * Row data for the ported list items. The legacy components read Relay
 * fragments (`IssueItem`, `PullRequestItem`, `IssueRowSecondaryQuery`); here
 * the same fields come from the REST issue and pull request bodies, mapped
 * once in the calling view (`issueRow`, `pullRow`).
 */
import type { Issue, Label, SimpleUser } from '../../api/issues';
import type { PullRequest } from '../../api/pulls';

export type RowState = 'OPEN' | 'CLOSED' | 'MERGED';
export type ReviewDecisionValue = 'APPROVED' | 'CHANGES_REQUESTED' | 'REVIEW_REQUIRED';

export interface CheckRollup {
  /** `success`, `pending`, `failure` or `error` (lower case, like `statusCheckRollup.state`). */
  state: string;
  successCount: number;
  totalCount: number;
}

export interface RowData {
  __typename: 'Issue' | 'PullRequest';
  id: string;
  number: number;
  title: string;
  href: string;
  state: RowState;
  /** `COMPLETED`, `NOT_PLANNED`, `DUPLICATE` (issues). */
  stateReason: string | null;
  isDraft: boolean;
  author: SimpleUser | null;
  createdAt: string | null;
  updatedAt: string | null;
  closedAt: string | null;
  labels: Label[];
  milestone: { title: string; url: string } | null;
  assignees: SimpleUser[];
  totalCommentsCount: number;
  reviewDecision?: ReviewDecisionValue | null;
  checks?: CheckRollup | null;
}

export function issueRow(i: Issue, href: string, milestoneHref: (title: string) => string): RowData {
  return {
    __typename: i.pull_request ? 'PullRequest' : 'Issue',
    id: i.node_id,
    number: i.number,
    title: i.title,
    href,
    state: i.pull_request?.merged_at ? 'MERGED' : i.state === 'open' ? 'OPEN' : 'CLOSED',
    stateReason: i.state_reason ? i.state_reason.toUpperCase() : null,
    isDraft: i.draft ?? false,
    author: i.user,
    createdAt: i.created_at,
    updatedAt: i.updated_at,
    closedAt: i.closed_at,
    labels: i.labels,
    milestone: i.milestone ? { title: i.milestone.title, url: milestoneHref(i.milestone.title) } : null,
    assignees: i.assignees,
    totalCommentsCount: i.comments,
  };
}

/**
 * A pull request row. `issue` (the same number from the issue endpoint) supplies labels,
 * assignees, milestone and the comment count, which the pulls serializer leaves empty.
 */
export function pullRow(
  p: PullRequest,
  href: string,
  milestoneHref: (title: string) => string,
  issue?: Issue,
  reviewDecision?: ReviewDecisionValue | null,
): RowData {
  const milestone = issue?.milestone ?? p.milestone;
  return {
    __typename: 'PullRequest',
    id: p.node_id,
    number: p.number,
    title: p.title,
    href,
    state: p.merged_at ? 'MERGED' : p.state === 'open' ? 'OPEN' : 'CLOSED',
    stateReason: null,
    isDraft: p.draft,
    author: p.user,
    createdAt: p.created_at,
    updatedAt: p.updated_at,
    closedAt: p.closed_at,
    labels: issue?.labels.length ? issue.labels : p.labels,
    milestone: milestone ? { title: milestone.title, url: milestoneHref(milestone.title) } : null,
    assignees: issue?.assignees.length ? issue.assignees : p.assignees,
    totalCommentsCount: issue?.comments ?? 0,
    reviewDecision: reviewDecision ?? null,
  };
}
