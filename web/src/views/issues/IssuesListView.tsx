/**
 * Issues index (`#/{owner}/{repo}/issues?q=&page=`), after the legacy
 * issues-react IssueIndexPage → List → Search (SearchBar + SearchBarActions)
 * → ListItems (ListView with ListItemsHeaderWithoutBulkActions: OpenClosedTabs,
 * filter pickers, SortingDropdown) → Pagination.
 *
 * Data: `GET /repos/{owner}/{repo}/issues` with the search qualifiers mapped
 * to its parameters (src/api/issues.ts `parseQuery`); the open/closed counts
 * come from the `Link: rel="last"` page of a `per_page=1` request. Free text
 * is matched against titles on the loaded page (the REST list has no text
 * search).
 */
import { IssueOpenedIcon, MilestoneIcon, SearchIcon, TagIcon, XIcon } from '@primer/octicons-react';
import { Button, Pagination, Spinner, TextInput } from '@primer/react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Link as RouterLink, useNavigate, useSearchParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { Blankslate } from '@primer/react/experimental';

import { ApiError } from '../../api/client';
import { ErrorBox } from '../../components/common';
import {
  countIssues,
  listAssignees,
  listIssues,
  listLabels,
  listMilestones,
  parseQuery,
  setQualifier,
  setStateQualifier,
  type Issue,
  type IssueListParams,
} from '../../api/issues';
import type { Client } from '../../api/client';
import { useCurrentRepo } from '../../repos/RepoContext';
import { useRepositoryFilterActions, type RepositoryFilterData } from '../../legacy/issues-shared/RepositoryFilterActions';
import { IssueItem, type MetadataField } from '../../legacy/list-view-items-issues-prs/IssueItem';
import { issueRow, type RowData } from '../../legacy/list-view-items-issues-prs/types';
import { NoResults } from '../../legacy/list-view-items-issues-prs/NoResults';
import { SortingDropdown, sortingItemSelected } from '../../legacy/list-view-items-issues-prs/sorting/SortingDropdown';
import { ListView } from '../../legacy/list-view/ListView/ListView';
import { ListViewMetadata } from '../../legacy/list-view/ListView/Metadata';
import { ListViewSectionFilterLink } from '../../legacy/list-view/ListView/SectionFilterLink';
import { href, issuePath, issuesPath, labelsPath, milestonesPath, newIssuePath } from './paths';
import styles from './IssuesListView.module.css';

export const DEFAULT_ISSUE_QUERY = 'is:issue state:open';
export const PAGE_SIZE = 25;

/** Legacy `kFormatter` (issues-shared/descriptions.ts). */
export const kFormatter = (num: number): string => Math.abs(num).toLocaleString();

export interface ListPage<T> {
  items: T[];
  open: number;
  closed: number;
  totalPages: number;
}

/** Resolve a `milestone:"title"` qualifier to the milestone number the REST endpoint expects. */
export async function resolveParams(api: Client, owner: string, repo: string, params: IssueListParams): Promise<IssueListParams> {
  if (!params.milestone || params.milestone === 'none' || params.milestone === '*' || /^\d+$/.test(params.milestone)) return params;
  const ms = await listMilestones(api, owner, repo, 'all');
  const m = ms.find((x) => x.title.toLowerCase() === params.milestone?.toLowerCase());
  return { ...params, milestone: m ? String(m.number) : '-1' };
}

export function useFilterData(owner: string, repo: string): RepositoryFilterData | undefined {
  const { api } = useApi();
  const [data, setData] = useState<RepositoryFilterData>();
  useEffect(() => {
    let live = true;
    const safe = <T,>(p: Promise<T[]>) => p.catch(() => [] as T[]);
    void Promise.all([safe(listLabels(api, owner, repo)), safe(listMilestones(api, owner, repo)), safe(listAssignees(api, owner, repo))]).then(
      ([labels, milestones, users]) => live && setData({ labels, milestones, users }),
    );
    return () => {
      live = false;
    };
  }, [api, owner, repo]);
  return data;
}

/**
 * The list endpoint answers 404 (or 501) when this server does not serve it yet: the repository
 * frame has already loaded, so the repository itself exists.
 */
export const isUnavailable = (e: unknown) => e instanceof ApiError && (e.status === 404 || e.status === 501);

function Unavailable() {
  return (
    <Blankslate spacious>
      <Blankslate.Visual>
        <IssueOpenedIcon size={24} />
      </Blankslate.Visual>
      <Blankslate.Heading>Issues are not available</Blankslate.Heading>
      <Blankslate.Description>This server does not serve issues for this repository yet.</Blankslate.Description>
    </Blankslate>
  );
}

export function IssuesListView() {
  const { loc } = useCurrentRepo();
  const { owner, repo } = loc;
  const { api } = useApi();
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const query = params.get('q') ?? DEFAULT_ISSUE_QUERY;
  const page = Math.max(1, Number(params.get('page') ?? 1) || 1);
  const [draft, setDraft] = useState(query);
  useEffect(() => setDraft(query), [query]);

  const [state, setState] = useState<{ status: 'loading' } | { status: 'error'; error: unknown } | { status: 'ok'; data: ListPage<Issue> }>({ status: 'loading' });
  const [refreshing, setRefreshing] = useState(false);

  useEffect(() => {
    let live = true;
    setRefreshing(true);
    void (async () => {
      const parsed = parseQuery(query);
      const base = await resolveParams(api, owner, repo, parsed.params);
      const [list, open, closed] = await Promise.all([
        listIssues(api, owner, repo, { ...base, per_page: PAGE_SIZE, page }),
        countIssues(api, owner, repo, { ...base, state: 'open' }),
        countIssues(api, owner, repo, { ...base, state: 'closed' }),
      ]);
      const text = parsed.text.toLowerCase();
      const items = list.items.filter((i) => !i.pull_request && (!text || i.title.toLowerCase().includes(text)));
      const total = base.state === 'closed' ? closed : base.state === 'all' ? open + closed : open;
      return { items, open, closed, totalPages: list.links.last ?? Math.max(page, Math.ceil(total / PAGE_SIZE)) };
    })().then(
      (data) => live && setState({ status: 'ok', data }),
      (error: unknown) => live && setState({ status: 'error', error }),
    ).finally(() => live && setRefreshing(false));
    return () => {
      live = false;
    };
  }, [api, owner, repo, query, page]);

  useEffect(() => {
    document.title = `Issues · ${owner}/${repo}`;
  }, [owner, repo]);

  const applyQuery = useCallback((q: string) => void navigate(issuesPath(owner, repo, q.trim())), [navigate, owner, repo]);
  const filterData = useFilterData(owner, repo);
  const filterActions = useRepositoryFilterActions({ data: filterData, applySectionFilter: applyQuery, query });

  const getMetadataHref = useCallback(
    (type: MetadataField, name: string) => href(issuesPath(owner, repo, setQualifier(DEFAULT_ISSUE_QUERY, type, name))),
    [owner, repo],
  );
  const milestoneHref = useCallback((title: string) => getMetadataHref('milestone', title), [getMetadataHref]);

  const actions = useMemo(
    () => [
      { key: 'spinner', render: () => (refreshing && state.status === 'ok' ? <Spinner size="small" /> : <></>) },
      ...filterActions,
      { key: 'sort-by', render: (nested: boolean) => <SortingDropdown query={query} onQueryChange={applyQuery} nested={nested} /> },
    ],
    [filterActions, query, applyQuery, refreshing, state.status],
  );

  const parsed = parseQuery(query);
  const isClosedTab = parsed.params.state === 'closed';
  const data = state.status === 'ok' ? state.data : null;
  const rows: RowData[] = (data?.items ?? []).map((i) => issueRow(i, href(issuePath(owner, repo, i.number)), milestoneHref));

  const tabs = (
    <div data-testid="list-view-section-filters">
      <ul className={`list-style-none ${styles.tabsContainer}`}>
        <li>
          <ListViewSectionFilterLink
            title="Open"
            isSelected={!isClosedTab}
            isLoading={!data}
            count={data ? kFormatter(data.open) : undefined}
            href={href(issuesPath(owner, repo, setStateQualifier(query, 'open')))}
          />
        </li>
        <li>
          <ListViewSectionFilterLink
            title="Closed"
            isSelected={isClosedTab}
            isLoading={!data}
            count={data ? kFormatter(data.closed) : undefined}
            href={href(issuesPath(owner, repo, setStateQualifier(query, 'closed')))}
          />
        </li>
      </ul>
    </div>
  );

  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <h1 className="sr-only">Issues</h1>
      <div className={styles.SearchContainer}>
        <div className={`${styles.filterContainer} ${styles.gap8} d-flex flex-row flex-1 min-width-0`}>
          <form
            className={`${styles.filter} d-flex flex-1 flex-column`}
            role="search"
            aria-label="Issues"
            onSubmit={(e) => {
              e.preventDefault();
              applyQuery(draft);
            }}
          >
            <TextInput
              aria-label="Search Issues"
              placeholder="Search Issues"
              leadingVisual={SearchIcon}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              className={styles.searchInput}
              block
              trailingAction={
                draft !== DEFAULT_ISSUE_QUERY ? (
                  <TextInput.Action onClick={() => applyQuery(DEFAULT_ISSUE_QUERY)} aria-label="Clear filter" icon={XIcon} />
                ) : undefined
              }
            />
          </form>
          <div className={`${styles.gap8} d-flex flex-wrap`}>
            <div className={`${styles.gap8} d-flex`}>
              <Button as={RouterLink} to={labelsPath(owner, repo)} leadingVisual={TagIcon}>
                Labels
              </Button>
              <Button as={RouterLink} to={milestonesPath(owner, repo)} leadingVisual={MilestoneIcon}>
                Milestones
              </Button>
            </div>
            <Button as={RouterLink} to={newIssuePath(owner, repo)} variant="primary">
              New issue
            </Button>
          </div>
        </div>

        {state.status === 'error' && !isUnavailable(state.error) ? <ErrorBox error={state.error} /> : null}

        <div>
          <div className={styles.listContainer}>
            <ListView
              title="Search results"
              totalCount={data ? (isClosedTab ? data.closed : data.open) : 0}
              titleHeaderTag="h2"
              singularUnits="issue"
              pluralUnits="issues"
              metadata={
                <ListViewMetadata
                  sectionFilters={tabs}
                  density="none"
                  actionsLabel="Actions"
                  actions={actions}
                  className={styles.ListViewMetadata_0}
                  assistiveAnnouncement={refreshing ? 'Loading query results' : undefined}
                />
              }
            >
              {rows.map((row) => (
                <div key={row.id} className={styles.listItem}>
                  <IssueItem
                    data={row}
                    repositoryOwner={owner}
                    repositoryName={repo}
                    sortingItemSelected={sortingItemSelected(query)}
                    getMetadataHref={getMetadataHref}
                    showCommentZeroCount={false}
                  />
                </div>
              ))}
              {data && rows.length === 0 ? <NoResults /> : null}
              {state.status === 'error' && isUnavailable(state.error) ? <Unavailable /> : null}
              {state.status === 'loading' ? (
                <div className="p-4 d-flex flex-justify-center" aria-busy="true">
                  <Spinner size="medium" />
                </div>
              ) : null}
            </ListView>
          </div>
          {data && data.totalPages > 1 ? (
            <Pagination
              pageCount={data.totalPages}
              currentPage={page}
              onPageChange={(e, n) => {
                e.preventDefault();
                void navigate(issuesPath(owner, repo, query, n));
              }}
              hrefBuilder={(n) => href(issuesPath(owner, repo, query, n))}
              marginPageCount={2}
              surroundingPageCount={2}
            />
          ) : null}
        </div>
      </div>
    </div>
  );
}
