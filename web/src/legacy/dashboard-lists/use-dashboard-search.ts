/**
 * Replaces the legacy `useQueries` over `/productivity_dashboard/{issues,pulls}?q=` (a Rails
 * endpoint) with the REST search: one `GET /search/issues` per qualifier, merged, de-duplicated
 * (legacy `dedupeById`), sorted by `updated_at` and cut to the result count.
 */
import { useEffect, useState } from 'react';
import { useApi } from '../../app/ApiContext';
import { repoFromUrl, searchIssues, type IssueSearchItem } from '../../api/search';
import { getMaxAgeValue, type MaxAgeQualifier, type QueryQualifier } from './types';

export function dedupeById<T extends { id: string | number }>(items: T[]): T[] {
  const seen = new Set<string | number>();
  return items.filter((item) => (seen.has(item.id) ? false : seen.add(item.id)));
}

export interface DashboardSearchState<T> {
  isLoading: boolean;
  isError: boolean;
  data: T[];
}

export function useDashboardSearch<T extends { id: number; updatedAt: string }>(
  baseQuery: string,
  qualifiers: QueryQualifier[],
  login: string,
  maxAge: MaxAgeQualifier,
  resultCount: number,
  map: (item: IssueSearchItem) => T,
): DashboardSearchState<T> {
  const { api } = useApi();
  const [state, setState] = useState<DashboardSearchState<T>>({ isLoading: true, isError: false, data: [] });
  const key = `${baseQuery}|${qualifiers.join(',')}|${login}|${maxAge}|${resultCount}`;

  useEffect(() => {
    let live = true;
    setState((s) => ({ ...s, isLoading: true }));
    const ageValue = getMaxAgeValue(maxAge);
    const ageQualifier = ageValue ? ` created:>=${ageValue}` : '';
    // The REST search takes the sort as parameters; `sort:` stays out of `q`.
    const base = baseQuery.replace(/\s*sort:\S+/, '');
    Promise.all(
      qualifiers.map((q) => searchIssues(api, `${base} ${q}:${login}${ageQualifier}`, { sort: 'updated', order: 'desc', per_page: 12 })),
    ).then(
      (results) => {
        if (!live) return;
        const data = dedupeById(results.flatMap((r) => r.items.map(map)))
          .sort((a, b) => new Date(b.updatedAt).getTime() - new Date(a.updatedAt).getTime())
          .slice(0, resultCount);
        setState({ isLoading: false, isError: false, data });
      },
      () => live && setState({ isLoading: false, isError: true, data: [] }),
    );
    return () => {
      live = false;
    };
    // `map` is a module-level function in the callers; the key covers every input.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, key]);

  return state;
}

export const repoOf = (item: IssueSearchItem) => repoFromUrl(item.repository_url);
