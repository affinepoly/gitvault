/**
 * Forks list controls of the legacy server-rendered page (/work/decoded/packages/forks:
 * Controls::{Period,Filter,Sort}Component and Forks::SearchOptionsResolver DEFAULTS: period 2y,
 * include [:active], sort by stargazer counts), applied client-side to the REST `/forks` list.
 * "Network" (forks of forks) needs the whole network, which `/forks` does not return, so it
 * matches nothing; "Open pull requests" sorting is not offered (no count in the REST body).
 */
import type { Repo } from '../../api/types';

export const PERIOD_OPTIONS = { '1mo': '1 month', '6mo': '6 months', '1y': '1 year', '2y': '2 years', '5y': '5 years', '': 'All time' } as const;
export type PeriodOption = keyof typeof PERIOD_OPTIONS;

export const TYPE_OPTIONS = { active: 'Active', inactive: 'Inactive', network: 'Network', archived: 'Archived', starred: 'Starred' } as const;
export const TYPE_DESCRIPTIONS: Record<TypeOption, string> = {
  active: 'Repositories with push activity',
  inactive: 'Repositories with no push activity',
  network: 'Forks of other forks',
  archived: 'Archived repositories',
  starred: 'Repositories with at least 1 star',
};
export type TypeOption = keyof typeof TYPE_OPTIONS;

export const SORT_OPTIONS = { stargazer_counts: 'Most starred', last_updated: 'Recently updated', open_issue_counts: 'Open issues' } as const;
export type SortOption = keyof typeof SORT_OPTIONS;

export interface ForkControls {
  period: PeriodOption;
  include: TypeOption[];
  sort: SortOption;
}

export const DEFAULT_CONTROLS: ForkControls = { period: '2y', include: ['active'], sort: 'stargazer_counts' };

const MONTHS: Record<Exclude<PeriodOption, ''>, number> = { '1mo': 1, '6mo': 6, '1y': 12, '2y': 24, '5y': 60 };

/** A fork counts as active when it was pushed to after it was created. */
export const isActive = (f: Repo): boolean => !!f.pushed_at && !!f.created_at && Date.parse(f.pushed_at) > Date.parse(f.created_at);
export const lastUpdated = (f: Repo): number => Date.parse(f.pushed_at ?? f.updated_at ?? f.created_at ?? '') || 0;

export function applyForkControls(forks: Repo[], c: ForkControls, now = new Date()): Repo[] {
  let since = 0;
  if (c.period) {
    const d = new Date(now);
    d.setMonth(d.getMonth() - MONTHS[c.period]);
    since = d.getTime();
  }
  const matches = (f: Repo) =>
    c.include.some((t) => {
      if (t === 'active') return isActive(f) && !f.archived;
      if (t === 'inactive') return !isActive(f) && !f.archived;
      if (t === 'archived') return !!f.archived;
      if (t === 'starred') return (f.stargazers_count ?? 0) > 0;
      return false;
    });
  const key = (f: Repo) => (c.sort === 'stargazer_counts' ? (f.stargazers_count ?? 0) : c.sort === 'open_issue_counts' ? (f.open_issues_count ?? 0) : lastUpdated(f));
  return forks
    .filter((f) => Math.max(lastUpdated(f), Date.parse(f.created_at ?? '') || 0) >= since)
    .filter(matches)
    .sort((a, b) => key(b) - key(a) || lastUpdated(b) - lastUpdated(a));
}

export function parseControls(q: URLSearchParams): ForkControls {
  const period = q.get('period');
  const include = (q.get('include') ?? '').split(',').filter((t): t is TypeOption => t in TYPE_OPTIONS);
  const sort = q.get('sort_by');
  return {
    period: period !== null && period in PERIOD_OPTIONS ? (period as PeriodOption) : DEFAULT_CONTROLS.period,
    include: q.has('include') ? include : DEFAULT_CONTROLS.include,
    sort: sort && sort in SORT_OPTIONS ? (sort as SortOption) : DEFAULT_CONTROLS.sort,
  };
}

/** Legacy `social_count`: 1.2k above 999. */
export const socialCount = (n: number): string => (n >= 1000 ? `${(Math.floor(n / 100) / 10).toString()}k` : String(n));
