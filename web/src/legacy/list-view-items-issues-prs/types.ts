/**
 * Row data for the ported list items. The legacy components read Relay
 * fragments (`IssueItem`, `PullRequestItem`, `IssueRowSecondaryQuery`); here
 * the same fields come from the REST issue and pull request bodies, mapped
 * once in the calling view (`issueRow`, `pullRow`).
 */
import type { Issue, Label, SimpleUser } from '../../api/issues';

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
