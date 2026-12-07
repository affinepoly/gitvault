/** Pull request state helpers for the pull request page, kept free of React and CSS for unit tests. */
import type { PullRequestFull, Review } from '../../api/pulls';

export type PullRequestStateType = 'OPEN' | 'CLOSED' | 'MERGED' | 'DRAFT';

/** Latest APPROVED / CHANGES_REQUESTED (or DISMISSED) review per reviewer, in submission order. */
export function latestOpinionatedReviews(reviews: Review[]): Review[] {
  const latest = new Map<string, Review>();
  for (const r of reviews) if (r.user && (r.state === 'APPROVED' || r.state === 'CHANGES_REQUESTED' || r.state === 'DISMISSED')) latest.set(r.user.login, r);
  return [...latest.values()].filter((r) => r.state !== 'DISMISSED');
}

/** Latest review of any submitted state per reviewer (sidebar Reviewers section). */
export function latestReviews(reviews: Review[]): Review[] {
  const latest = new Map<string, Review>();
  for (const r of reviews) {
    if (!r.user || r.state === 'PENDING') continue;
    const prev = latest.get(r.user.login);
    // A later comment-only review does not replace an approval or change request.
    if (!prev || r.state !== 'COMMENTED' || prev.state === 'COMMENTED') latest.set(r.user.login, r);
  }
  return [...latest.values()];
}

export const pullState = (p: Pick<PullRequestFull, 'merged' | 'merged_at' | 'state' | 'draft'>): PullRequestStateType =>
  p.merged || p.merged_at ? 'MERGED' : p.state === 'closed' ? 'CLOSED' : p.draft ? 'DRAFT' : 'OPEN';

/**
 * Default title of a new pull request (legacy compare view): the commit message summary when the
 * branch has a single commit, otherwise the head branch name with its last path segment
 * humanized ("feature/fix-merged-event" -> "Fix merged event").
 */
export function defaultPullTitle(head: string, commits: Array<{ commit: { message: string } }>): string {
  const only = commits.length === 1 ? commits[0]?.commit?.message : undefined;
  if (commits.length === 1) return typeof only === 'string' ? (only.split('\n')[0] ?? '') : '';
  const name = (head.split('/').pop() ?? head).replace(/[-_]+/g, ' ').trim();
  return name ? name[0]!.toUpperCase() + name.slice(1) : '';
}
