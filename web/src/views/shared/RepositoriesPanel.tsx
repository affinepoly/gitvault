/**
 * Repository list with filter, sort, density toggle and pagination, as on the
 * legacy organisation and user repository pages: the imported `ReposList`,
 * `NoReposMessage`, `ReposListLoadingSkeleton` and `ReposListProTip`, with the
 * legacy `useListResults` URL state (`?q=` and `?page=`, other params kept).
 */
import { SearchIcon } from '@primer/octicons-react';
import { Pagination, TextInput } from '@primer/react';
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { useSearchParams } from 'react-router-dom';

import type { Repository } from '../../api/users';
import { ErrorBox, useAsync } from '../../components/common';
import { addSortToQuery, getSortFromQuery } from '../../legacy/dashboard-sorting-dropdown/utils/query';
import { NoReposBlankslate } from '../../legacy/repos-list-blankslate/components/NoReposMessage';
import { ReposList } from '../../legacy/repos-list/components/ReposList';
import { ReposListLoadingSkeleton } from '../../legacy/repos-list/components/ReposListLoadingSkeleton';
import { ReposListProTip } from '../../legacy/repos-list/components/ReposListProTip';
import { defaultSortingOptions } from '../../legacy/repos-list/utils/sorting-options';
import { filterRepositories, toRepositoryItem } from './repository-item';
import styles from './RepositoriesPanel.module.css';

const PER_PAGE = 30;
const DEFAULT_SORTING_KEY = 'updated';

/** Legacy `useListResults`, keeping unrelated params such as `tab`. */
export function useListResults() {
  const [params, setParams] = useSearchParams();
  const fetchedQuery = params.get('q') || '';
  const currentPage = Number(params.get('page')) || 1;
  function fetchResults({ q, page = 1 }: { q: string; page?: number }) {
    const next = new URLSearchParams(params);
    if (q) next.set('q', q);
    else next.delete('q');
    if (page > 1) next.set('page', String(page));
    else next.delete('page');
    setParams(next);
  }
  return { fetchedQuery, currentPage, fetchResults };
}

export interface RepositoriesPanelProps {
  /** Loads every repository to list (filtering and paging happen here). */
  load: () => Promise<Repository[]>;
  deps: unknown[];
  showNameWithOwner?: boolean;
  /** Extra filter controls shown next to the search input (type / language menus). */
  filters?: (query: string, setQuery: (q: string) => void) => ReactNode;
  /** Applied before the query filter, e.g. the selected type. */
  preFilter?: (r: Repository) => boolean;
  emptyMessage: { heading: string; description?: string };
  placeholder?: string;
}

export function RepositoriesPanel({ load, deps, showNameWithOwner = false, filters, preFilter, emptyMessage, placeholder = 'Find a repository…' }: RepositoriesPanelProps) {
  const state = useAsync(load, deps);
  const { fetchedQuery, currentPage, fetchResults } = useListResults();
  const [query, setQuery] = useState(fetchedQuery);
  const [compact, setCompact] = useState(false);
  useEffect(() => setQuery(fetchedQuery), [fetchedQuery]);

  const filtered = useMemo(() => {
    if (state.status !== 'ok') return [];
    return filterRepositories(preFilter ? state.data.filter(preFilter) : state.data, fetchedQuery);
  }, [state, fetchedQuery, preFilter]);

  const pageCount = Math.max(1, Math.ceil(filtered.length / PER_PAGE));
  const pageItems = filtered.slice((currentPage - 1) * PER_PAGE, currentPage * PER_PAGE).map(toRepositoryItem);
  const textQuery = fetchedQuery.replace(/\s*sort:\S+/, '').trim();

  return (
    <div>
      <div className={styles.filterBar}>
        <form
          role="search"
          className={styles.search}
          onSubmit={(e) => {
            e.preventDefault();
            fetchResults({ q: query.trim() });
          }}
        >
          <TextInput block leadingVisual={SearchIcon} aria-label={placeholder.replace('…', '')} placeholder={placeholder} value={query} onChange={(e) => setQuery(e.target.value)} />
        </form>
        {filters?.(fetchedQuery, (q) => fetchResults({ q }))}
      </div>
      {state.status === 'loading' ? (
        <ReposListLoadingSkeleton />
      ) : state.status === 'error' ? (
        <ErrorBox error={state.error} />
      ) : (
        <>
          <div className={styles.listWrapper}>
            <ReposList
              query={textQuery}
              showNameWithOwner={showNameWithOwner}
              compactMode={compact}
              onCompactModeChanged={setCompact}
              repositoryCount={filtered.length}
              repos={pageItems}
              onSortingItemSelect={(sort) => fetchResults({ q: addSortToQuery(fetchedQuery, sort) })}
              sortingItemSelected={getSortFromQuery(fetchedQuery)}
              defaultSortingKey={DEFAULT_SORTING_KEY}
              sortingOptions={defaultSortingOptions}
              noReposMessage={
                <NoReposBlankslate
                  message={
                    currentPage > pageCount && filtered.length > 0
                      ? { heading: 'No more repositories.', description: 'Visit a lower page.' }
                      : fetchedQuery
                        ? { heading: 'No repositories matched your search.', description: 'Try a different search query.' }
                        : emptyMessage
                  }
                />
              }
            />
          </div>
          {pageCount > 1 ? (
            <Pagination
              pageCount={pageCount}
              currentPage={currentPage}
              hrefBuilder={(n) => `#?page=${n}`}
              onPageChange={(e, page) => {
                e.preventDefault();
                window.scrollTo({ top: 0 });
                fetchResults({ q: fetchedQuery, page });
              }}
            />
          ) : null}
          <ReposListProTip savedViewsAvailable={false} />
        </>
      )}
    </div>
  );
}
