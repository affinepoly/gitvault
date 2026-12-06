/** Client-side filters of the issue and pull request lists (no React, for unit tests). */
import type { IssueListParams } from '../../api/issues';
import type { RowData } from '../../legacy/list-view-items-issues-prs/types';

/** Page-local filtering of pull request rows by the qualifiers `GET /pulls` does not take. */
export function filterPullRows(rows: RowData[], p: IssueListParams, text: string): RowData[] {
  const eq = (a: string | undefined, b: string) => a?.toLowerCase() === b.toLowerCase();
  const labels = p.labels ? p.labels.split(',') : [];
  return rows.filter(
    (r) =>
      labels.every((l) => r.labels.some((x) => eq(x.name, l))) &&
      (!p.creator || eq(r.author?.login, p.creator)) &&
      (!p.assignee || (p.assignee === 'none' ? r.assignees.length === 0 : r.assignees.some((a) => eq(a.login, p.assignee ?? '')))) &&
      (!p.milestone || (p.milestone === 'none' ? !r.milestone : eq(r.milestone?.title, p.milestone))) &&
      (!text || r.title.toLowerCase().includes(text)),
  );
}
