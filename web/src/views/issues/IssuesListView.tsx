/**
 * Issues index (`/{owner}/{repo}/issues?q=&page=`), after the legacy
 * issues-react IssueIndexPage → List → Search (SearchBar + SearchBarActions)
 * → ListItems (ListView with ListItemsHeaderWithoutBulkActions: OpenClosedTabs,
 * filter pickers, SortingDropdown) → Pagination.
 *
 * Data: `GET /repos/{owner}/{repo}/issues` with the search qualifiers mapped
 * to its parameters (src/api/issues.ts `parseQuery`); the open/closed counts
 * come from the `Link: rel="last"` page of a `per_page=1` request. Free text
 * is matched against titles on the loaded page (the REST list has no text
 * search).
 *
 * The pull request index (`kind="pulls"`, views/pulls/PullsListView.tsx) uses the same page
 * frame, like the legacy issues-react list did for `is:pr` queries: rows come from
 * `GET /pulls` (state, sort), joined with the issue endpoint for labels, assignees,
 * milestone and comment counts, and the review decision from each open pull request's
 * reviews. The label, milestone, assignee and author qualifiers filter the loaded page,
 * since `GET /pulls` has no such parameters.
 */
import { GitPullRequestIcon, IssueOpenedIcon, MilestoneIcon, SearchIcon, TagIcon, XIcon } from '@primer/octicons-react';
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
import { countPulls, listPulls, listReviews, reviewDecision, type PullListParams } from '../../api/pulls';
import type { Client } from '../../api/client';
import { useCurrentRepo } from '../../repos/RepoContext';
import { useRepositoryFilterActions, type RepositoryFilterData } from '../../legacy/issues-shared/RepositoryFilterActions';
import { IssueItem, type MetadataField } from '../../legacy/list-view-items-issues-prs/IssueItem';
import { issueRow, pullRow, type RowData } from '../../legacy/list-view-items-issues-prs/types';
import { filterPullRows, issueCountQuery } from './list-filters';
import { searchIssues } from '../../api/search';
import { NoResults } from '../../legacy/list-view-items-issues-prs/NoResults';
import { SortingDropdown, sortingItemSelected } from '../../legacy/list-view-items-issues-prs/sorting/SortingDropdown';
import { ListView } from '../../legacy/list-view/ListView/ListView';
import { ListViewMetadata } from '../../legacy/list-view/ListView/Metadata';
import { ListViewSectionFilterLink } from '../../legacy/list-view/ListView/SectionFilterLink';
import { href, issuePath, issuesPath, labelsPath, milestonesPath, newIssuePath, newPullPath, pullPath, pullsPath } from './paths';
import styles from './IssuesListView.module.css';

export const DEFAULT_ISSUE_QUERY = 'is:issue state:open';
/** Legacy `REPO_PULLS_DEFAULT_QUERY` (pull-requests/routes/repo-pulls-dashboard-content-route.ts). */
export const DEFAULT_PULL_QUERY = 'is:pr state:open';

export type ListKind = 'issues' | 'pulls';
export const PAGE_SIZE = 25;

/** Legacy `kFormatter` (issues-shared/descriptions.ts). */
export const kFormatter = (num: number): string => Math.abs(num).toLocaleString();

export interface ListPage {
  rows: RowData[];
  open: number;
  closed: number;
  totalPages: number;
}

/** Resolve a `milestone:"title"` qualifier to the milestone number the REST endpoint expects. */
/**
 * Issue count of a list tab without pull requests: the search API's `total_count` for `is:issue`
 * (as legacy); where search is not served, the REST count minus the pull requests in that state.
 */
async function countIssuesOnly(api: Client, owner: string, repo: string, query: string, base: IssueListParams, state: 'open' | 'closed'): Promise<number> {
  try {
    return (await searchIssues(api, issueCountQuery(query, owner, repo, state), { per_page: 1 })).total_count;
  } catch {
    const [all, pulls] = await Promise.all([countIssues(api, owner, repo, { ...base, state }), countPulls(api, owner, repo, { state }).catch(() => 0)]);
    return Math.max(0, all - pulls);
  }
}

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

/** `GET /pulls` sorts: comments map to legacy `popularity`. */
function pullListParams(p: IssueListParams): PullListParams {
  const sort = p.sort === 'comments' ? 'popularity' : p.sort;
  return { state: p.state ?? 'open', ...(sort ? { sort, direction: p.direction ?? 'desc' } : {}) };
}

async function loadPulls(
  api: Client,
  owner: string,
  repo: string,
  query: string,
  page: number,
  rowHref: (n: number) => string,
  milestoneHref: (t: string) => string,
): Promise<ListPage> {
  const parsed = parseQuery(query);
  const params = pullListParams(parsed.params);
  const [list, open, closed] = await Promise.all([
    listPulls(api, owner, repo, { ...params, per_page: PAGE_SIZE, page }),
    countPulls(api, owner, repo, { state: 'open' }),
    countPulls(api, owner, repo, { state: 'closed' }),
  ]);
  const numbers = new Set(list.items.map((p) => p.number));
  const [issueList, decisions] = await Promise.all([
    listIssues(api, owner, repo, { state: params.state, per_page: 100 }).then(
      (r) => r.items.filter((i) => numbers.has(i.number)),
      () => [] as Issue[],
    ),
    Promise.all(
      list.items.map((p) => (p.state === 'open' ? listReviews(api, owner, repo, p.number).then(reviewDecision, () => null) : Promise.resolve(null))),
    ),
  ]);
  const byNumber = new Map(issueList.map((i) => [i.number, i]));
  const rows = list.items.map((p, i) =>
    pullRow(p, rowHref(p.number), milestoneHref, byNumber.get(p.number), decisions[i] ?? (p.requested_reviewers.length ? 'REVIEW_REQUIRED' : null)),
  );
  const total = params.state === 'closed' ? closed : params.state === 'all' ? open + closed : open;
  return {
    rows: filterPullRows(rows, parsed.params, parsed.text.toLowerCase()),
    open,
    closed,
    totalPages: list.links.last ?? Math.max(page, Math.ceil(total / PAGE_SIZE)),
  };
}

/**
 * The list endpoint answers 404 (or 501) when this server does not serve it yet: the repository
 * frame has already loaded, so the repository itself exists.
 */
export const isUnavailable = (e: unknown) => e instanceof ApiError && (e.status === 404 || e.status === 501);

function Unavailable({ isPulls }: { isPulls: boolean }) {
  const noun = isPulls ? 'Pull requests' : 'Issues';
  return (
    <Blankslate spacious>
      <Blankslate.Visual>{isPulls ? <GitPullRequestIcon size={24} /> : <IssueOpenedIcon size={24} />}</Blankslate.Visual>
      <Blankslate.Heading>{noun} are not available</Blankslate.Heading>
      <Blankslate.Description>This server does not serve {noun.toLowerCase()} for this repository yet.</Blankslate.Description>
    </Blankslate>
  );
}

export function IssuesListView({ kind = 'issues' }: { kind?: ListKind }) {
  const isPulls = kind === 'pulls';
  const defaultQuery = isPulls ? DEFAULT_PULL_QUERY : DEFAULT_ISSUE_QUERY;
  const listPath = isPulls ? pullsPath : issuesPath;
  const { loc } = useCurrentRepo();
  const { owner, repo } = loc;
  const { api } = useApi();
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const query = params.get('q') ?? defaultQuery;
  const page = Math.max(1, Number(params.get('page') ?? 1) || 1);
  const [draft, setDraft] = useState(query);
  useEffect(() => setDraft(query), [query]);

  const [state, setState] = useState<{ status: 'loading' } | { status: 'error'; error: unknown } | { status: 'ok'; data: ListPage }>({ status: 'loading' });
  const [refreshing, setRefreshing] = useState(false);

  useEffect(() => {
    let live = true;
    setRefreshing(true);
    const milestoneLink = (title: string) => href(listPath(owner, repo, setQualifier(defaultQuery, 'milestone', title)));
    void (async (): Promise<ListPage> => {
      if (isPulls) return loadPulls(api, owner, repo, query, page, (n) => href(pullPath(owner, repo, n)), milestoneLink);
      const parsed = parseQuery(query);
      const base = await resolveParams(api, owner, repo, parsed.params);
      const [list, open, closed] = await Promise.all([
        listIssues(api, owner, repo, { ...base, per_page: PAGE_SIZE, page }),
        countIssuesOnly(api, owner, repo, query, base, 'open'),
        countIssuesOnly(api, owner, repo, query, base, 'closed'),
      ]);
      const text = parsed.text.toLowerCase();
      const items = list.items.filter((i) => !i.pull_request && (!text || i.title.toLowerCase().includes(text)));
      const total = base.state === 'closed' ? closed : base.state === 'all' ? open + closed : open;
      const rows = items.map((i) => issueRow(i, href(issuePath(owner, repo, i.number)), milestoneLink));
      return { rows, open, closed, totalPages: list.links.last ?? Math.max(page, Math.ceil(total / PAGE_SIZE)) };
    })().then(
      (data) => live && setState({ status: 'ok', data }),
      (error: unknown) => live && setState({ status: 'error', error }),
    ).finally(() => live && setRefreshing(false));
    return () => {
      live = false;
    };
  }, [api, owner, repo, query, page, isPulls, defaultQuery, listPath]);

  useEffect(() => {
    document.title = `${isPulls ? 'Pull requests' : 'Issues'} · ${owner}/${repo}`;
  }, [owner, repo, isPulls]);

  const applyQuery = useCallback((q: string) => void navigate(listPath(owner, repo, q.trim())), [navigate, owner, repo, listPath]);
  const filterData = useFilterData(owner, repo);
  const filterActions = useRepositoryFilterActions({ data: filterData, applySectionFilter: applyQuery, query });

  const getMetadataHref = useCallback(
    (type: MetadataField, name: string) => href(listPath(owner, repo, setQualifier(defaultQuery, type, name))),
    [owner, repo, listPath, defaultQuery],
  );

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
  const rows: RowData[] = data?.rows ?? [];
  const noun = isPulls ? 'Pull requests' : 'Issues';

  const tabs = (
    <div data-testid="list-view-section-filters">
      <ul className={`list-style-none ${styles.tabsContainer}`}>
        <li>
          <ListViewSectionFilterLink
            title="Open"
            isSelected={!isClosedTab}
            isLoading={!data}
            count={data ? kFormatter(data.open) : undefined}
            href={href(listPath(owner, repo, setStateQualifier(query, 'open')))}
          />
        </li>
        <li>
          <ListViewSectionFilterLink
            title="Closed"
            isSelected={isClosedTab}
            isLoading={!data}
            count={data ? kFormatter(data.closed) : undefined}
            href={href(listPath(owner, repo, setStateQualifier(query, 'closed')))}
          />
        </li>
      </ul>
    </div>
  );

  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <h1 className="sr-only">{noun}</h1>
      <div className={styles.SearchContainer}>
        <div className={`${styles.filterContainer} ${styles.gap8} d-flex flex-row flex-1 min-width-0`}>
          <form
            className={`${styles.filter} d-flex flex-1 flex-column`}
            role="search"
            aria-label={noun}
            onSubmit={(e) => {
              e.preventDefault();
              applyQuery(draft);
            }}
          >
            <TextInput
              aria-label={`Search ${noun}`}
              placeholder={`Search ${noun}`}
              leadingVisual={SearchIcon}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              className={styles.searchInput}
              block
              trailingAction={
                draft !== defaultQuery ? (
                  <TextInput.Action onClick={() => applyQuery(defaultQuery)} aria-label="Clear filter" icon={XIcon} />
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
            <Button as={RouterLink} to={isPulls ? newPullPath(owner, repo, undefined, undefined) : newIssuePath(owner, repo)} variant="primary">
              {isPulls ? 'New pull request' : 'New issue'}
            </Button>
          </div>
        </div>

        {state.status === 'error' && !isUnavailable(state.error) ? <ErrorBox error={state.error} /> : null}

        <div>
          {/* While a new query loads, the previous rows stay on screen: mark the list busy so
              assistive technology (and tests) wait for the new results instead of reading stale rows. */}
          <div className={styles.listContainer} aria-busy={refreshing && state.status === 'ok' ? true : undefined}>
            <ListView
              title="Search results"
              totalCount={data ? (isClosedTab ? data.closed : data.open) : 0}
              titleHeaderTag="h2"
              singularUnits={isPulls ? 'pull request' : 'issue'}
              pluralUnits={isPulls ? 'pull requests' : 'issues'}
              // Empty, unavailable and loading states replace the list (ListView renders a <div>
              // instead of a <ul> without rows), so they are not non-item children of a list.
              emptyState={
                state.status === 'loading' ? (
                  <div className="p-4 d-flex flex-justify-center" aria-busy="true">
                    <Spinner size="medium" />
                  </div>
                ) : state.status === 'error' && isUnavailable(state.error) ? (
                  <Unavailable isPulls={isPulls} />
                ) : data && rows.length === 0 ? (
                  <NoResults />
                ) : undefined
              }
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
                <div key={row.id} className={styles.listItem} role="none">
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
            </ListView>
          </div>
          {data && data.totalPages > 1 ? (
            <Pagination
              pageCount={data.totalPages}
              currentPage={page}
              onPageChange={(e, n) => {
                e.preventDefault();
                void navigate(listPath(owner, repo, query, n));
              }}
              hrefBuilder={(n) => href(listPath(owner, repo, query, n))}
              marginPageCount={2}
              surroundingPageCount={2}
            />
          ) : null}
        </div>
      </div>
    </div>
  );
}
