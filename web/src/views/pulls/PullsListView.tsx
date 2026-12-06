/**
 * Pull request index (`#/{owner}/{repo}/pulls?q=&page=`). Shares the issues list page
 * (views/issues/IssuesListView.tsx) with `kind="pulls"`: default query `is:pr state:open`,
 * rows from `GET /pulls` rendered with the legacy PullRequestItem layout (state icon,
 * draft/merged states, review decision).
 *
 * Changed from legacy RepoPullsDashboard: the dashboard sidebar, quick filters, bulk
 * actions and saved views are not ported.
 */
import { IssuesListView } from '../issues/IssuesListView';

export function PullsListView() {
  return <IssuesListView kind="pulls" />;
}
