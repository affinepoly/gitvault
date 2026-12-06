/**
 * Helpers for notification threads: legacy filter query parsing (`is:`,
 * `reason:`, `repo:`, `org:`, free text), reason labels, subject numbers and
 * links into the app.
 */
import type { Thread } from '../../api/notifications';
import { tokenizeQuery } from '../../legacy/shims/filter-query';
import { commitPath, issuePath, pullRequestPath, releasePath, repositoryPath } from '../../legacy/shims/paths';

/** Legacy `notifications/_reason` labels. */
export const REASON_LABELS: Record<string, string> = {
  approval_requested: 'approval requested',
  assign: 'assigned',
  author: 'author',
  ci_activity: 'ci activity',
  comment: 'comment',
  invitation: 'invitation',
  manual: 'subscribed',
  mention: 'mention',
  review_requested: 'review requested',
  security_alert: 'security alert',
  state_change: 'state change',
  subscribed: 'subscribed',
  team_mention: 'team mention',
};

export const reasonLabel = (r: string) => REASON_LABELS[r] ?? r.replaceAll('_', ' ');

/** Number at the end of the subject API URL (`.../issues/12`, `.../pulls/12`). */
export function subjectNumber(t: Thread): number | null {
  const m = t.subject.url?.match(/\/(?:issues|pulls)\/(\d+)$/);
  return m ? Number(m[1]) : null;
}

/** App link for a thread's subject. */
export function subjectHref(t: Thread): string {
  const owner = t.repository.owner.login;
  const repo = t.repository.name;
  const n = subjectNumber(t);
  if (t.subject.type === 'PullRequest' && n) return pullRequestPath({ owner, repo, number: n });
  if (t.subject.type === 'Issue' && n) return issuePath({ owner, repo, number: n });
  const sha = t.subject.url?.match(/\/commits\/([0-9a-f]+)$/)?.[1];
  if (t.subject.type === 'Commit' && sha) return commitPath({ owner, repo, sha });
  if (t.subject.type === 'Release') return releasePath({ owner, repo, tag: t.subject.title });
  return repositoryPath({ owner, repo });
}

export interface ParsedQuery {
  unread?: boolean;
  reasons: string[];
  repos: string[];
  orgs: string[];
  types: string[];
  text: string[];
}

export function parseQuery(query: string): ParsedQuery {
  const out: ParsedQuery = { reasons: [], repos: [], orgs: [], types: [], text: [] };
  for (const s of tokenizeQuery(query)) {
    if (s.type === 'text') {
      if (s.value.trim()) out.text.push(s.value.trim().toLowerCase());
      continue;
    }
    if (s.type !== 'filter') continue;
    const vals = s.values.map((v) => v.toLowerCase());
    if (s.key === 'is') {
      if (vals.includes('unread')) out.unread = true;
      if (vals.includes('read')) out.unread = false;
      for (const v of vals) {
        if (v === 'issue') out.types.push('issue');
        if (v === 'pr' || v === 'pull-request') out.types.push('pullrequest');
        if (v === 'release') out.types.push('release');
        if (v === 'commit') out.types.push('commit');
      }
    } else if (s.key === 'reason') out.reasons.push(...vals.map((v) => v.replaceAll('-', '_')));
    else if (s.key === 'repo') out.repos.push(...vals);
    else if (s.key === 'org') out.orgs.push(...vals);
  }
  return out;
}

export function matches(t: Thread, q: ParsedQuery): boolean {
  if (q.unread !== undefined && t.unread !== q.unread) return false;
  if (q.reasons.length && !q.reasons.includes(t.reason)) return false;
  if (q.repos.length && !q.repos.includes(t.repository.full_name.toLowerCase())) return false;
  if (q.orgs.length && !q.orgs.includes(t.repository.owner.login.toLowerCase())) return false;
  if (q.types.length && !q.types.includes(t.subject.type.toLowerCase())) return false;
  const title = t.subject.title.toLowerCase();
  return q.text.every((w) => title.includes(w));
}

/** Group threads by repository, keeping the order of first appearance (newest first). */
export function groupByRepository(threads: Thread[]): { repo: Thread['repository']; threads: Thread[] }[] {
  const groups = new Map<string, { repo: Thread['repository']; threads: Thread[] }>();
  for (const t of threads) {
    const g = groups.get(t.repository.full_name);
    if (g) g.threads.push(t);
    else groups.set(t.repository.full_name, { repo: t.repository, threads: [t] });
  }
  return [...groups.values()];
}

/** Legacy "Group by date" buckets. */
export function dateBucket(iso: string, now = Date.now()): string {
  const d = new Date(iso);
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  const diff = (start.getTime() - d.getTime()) / 86_400_000;
  if (d.getTime() >= start.getTime()) return 'Today';
  if (diff < 1) return 'Yesterday';
  if (diff < 7) return 'This week';
  if (diff < 31) return 'This month';
  return 'Older';
}
