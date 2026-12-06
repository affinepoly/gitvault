/**
 * Search (`/search?q=&type=&s=&o=&p=`), the legacy blackbird-search page
 * layout: "Filter by" pane with the imported TypeGroup (counts from each REST
 * endpoint's `total_count`) and qualifier dropdowns (imported SearchDropdown),
 * a sub header with result count and the imported SortMenu, the imported
 * result renderers fed through `to-blackbird.ts`, and pagination.
 *
 * Types: repositories, issues, pull requests (`/search/issues` with `is:issue`
 * / `is:pr`), users; code is listed but shows a stub, as REST has no code
 * search here.
 */
import { arr, num } from '../../api/shape';
import { CodeIcon, GitPullRequestIcon, IssueOpenedIcon, PeopleIcon, RepoIcon, SearchIcon } from '@primer/octicons-react';
import { ActionList, Pagination, Spinner, TextInput } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { useEffect, useMemo, useState } from 'react';
import { useNavigate, useSearchParams } from 'react-router-dom';

import { searchIssues, searchRepositories, searchUsers, type SearchResult } from '../../api/search';
import { useApi } from '../../app/ApiContext';
import { ErrorBox } from '../../components/common';
import { CountMode } from '../../legacy/count/Count';
import TypeGroup from '../../legacy/blackbird-search/components/FacetsPane/TypeGroup';
import Issues from '../../legacy/blackbird-search/components/results/Issues';
import PullRequests from '../../legacy/blackbird-search/components/results/PullRequests';
import Repositories from '../../legacy/blackbird-search/components/results/Repositories';
import Users from '../../legacy/blackbird-search/components/results/Users';
import SortMenu from '../../legacy/blackbird-search/components/SortMenu';
import type { SearchKindCount } from '../../legacy/blackbird-search/hooks/use-search-result-counts';
import { IssueSortItems, RepoSortItems, UserSortItems, type SearchResponse, type SortItem } from '../../legacy/blackbird-search/types/blackbird-types';
import { SearchDropdown, type SearchDropdownItem } from '../../legacy/search-dropdown/SearchDropdown';
import { useShellHeader, type ShellHeader } from '../../shell/ShellContext';
import { languageColor } from '../shared/languages';
import styles from './SearchPage.module.css';
import { queryWords, toIssueResult, toRepositoryResult, toUserResult } from './to-blackbird';

type Kind = 'repositories' | 'issues' | 'pullrequests' | 'users' | 'code';
const KINDS: { name: Kind; readableNamePlural: string; icon: typeof RepoIcon }[] = [
  { name: 'code', readableNamePlural: 'code', icon: CodeIcon },
  { name: 'repositories', readableNamePlural: 'repositories', icon: RepoIcon },
  { name: 'issues', readableNamePlural: 'issues', icon: IssueOpenedIcon },
  { name: 'pullrequests', readableNamePlural: 'pull requests', icon: GitPullRequestIcon },
  { name: 'users', readableNamePlural: 'users', icon: PeopleIcon },
];
const PER_PAGE = 10;
/** REST search returns at most 1000 results. */
const MAX_RESULTS = 1000;

function parseKind(t: string | null): Kind {
  if (t === 'issues' || t === 'pullrequests' || t === 'users' || t === 'code') return t;
  return 'repositories';
}

const withQualifier = (q: string, qualifier: string) => (q.includes(qualifier) ? q : `${q} ${qualifier}`.trim());

/** Blackbird sort keys → REST `sort`. */
function restSort(kind: Kind, s: string): string | undefined {
  if (!s) return undefined;
  if (kind === 'users' && s === 'joined') return 'joined';
  return s;
}

async function countFor(api: ReturnType<typeof useApi>['api'], kind: Kind, q: string): Promise<number> {
  if (kind === 'code') return 0;
  const r = await runSearch(api, kind, q, { per_page: 1 });
  return r.total_count;
}

function runSearch(api: ReturnType<typeof useApi>['api'], kind: Kind, q: string, o: { sort?: string; order?: 'asc' | 'desc'; page?: number; per_page?: number }): Promise<SearchResult<unknown>> {
  if (kind === 'repositories') return searchRepositories(api, q, o);
  if (kind === 'users') return searchUsers(api, q, o);
  if (kind === 'issues') return searchIssues(api, withQualifier(q, 'is:issue'), o);
  return searchIssues(api, withQualifier(q, 'is:pr'), o);
}

const LANGUAGES = ['Rust', 'TypeScript', 'JavaScript', 'Go', 'Python', 'Shell', 'CSS', 'HTML', 'HCL', 'Ruby', 'Java', 'C', 'C++'];
const STATES = [
  { id: 'is:open', text: 'Open' },
  { id: 'is:closed', text: 'Closed' },
];

export function SearchPage() {
  const { api, user } = useApi();
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const q = params.get('q') ?? '';
  const kind = parseKind(params.get('type'));
  const s = params.get('s') ?? '';
  const o = params.get('o') === 'asc' ? 'asc' : 'desc';
  const page = Math.max(1, Number(params.get('p')) || 1);
  const [draft, setDraft] = useState(q);
  useEffect(() => setDraft(q), [q]);

  const header = useMemo<ShellHeader>(() => ({ crumbs: [{ label: 'Search', href: '/search' }] }), []);
  useShellHeader(header);
  document.title = q ? `${kind === 'pullrequests' ? 'Pull request' : kind[0]!.toUpperCase() + kind.slice(1, -1)} search results · GitVault` : 'Search · GitVault';

  const [counts, setCounts] = useState<Record<string, number | null>>({});
  useEffect(() => {
    if (!q) return;
    let live = true;
    setCounts({});
    for (const k of KINDS) {
      countFor(api, k.name, q).then(
        (n) => live && setCounts((c) => ({ ...c, [k.name]: n })),
        () => live && setCounts((c) => ({ ...c, [k.name]: 0 })),
      );
    }
    return () => {
      live = false;
    };
  }, [api, q]);

  const [rawState, setState] = useState<{ status: 'idle' } | { status: 'loading' } | { status: 'error'; error: unknown } | { status: 'ok'; data: SearchResult<unknown>; ms: number; key: string }>({ status: 'idle' });
  useEffect(() => {
    if (!q || kind === 'code') {
      setState({ status: 'idle' });
      return;
    }
    let live = true;
    const t0 = performance.now();
    setState({ status: 'loading' });
    runSearch(api, kind, q, { sort: restSort(kind, s), order: s ? o : undefined, page, per_page: PER_PAGE }).then(
      (data) => live && setState({ status: 'ok', data: { ...data, total_count: num(data.total_count), items: arr(data.items) }, ms: Math.round(performance.now() - t0), key: `${kind}\n${q}` }),
      (error: unknown) => live && setState({ status: 'error', error }),
    );
    return () => {
      live = false;
    };
  }, [api, kind, q, s, o, page]);

  // Results of a previous type must never reach the renderers of the new one.
  const state = rawState.status === 'ok' && rawState.key !== `${kind}\n${q}` ? ({ status: 'loading' } as const) : rawState;

  const go = (next: Record<string, string | null>) => {
    const p = new URLSearchParams(params);
    for (const [k, v] of Object.entries(next)) {
      if (v === null || v === '') p.delete(k);
      else p.set(k, v);
    }
    navigate(`/search?${p.toString()}`);
  };
  const setQualifier = (key: string, value: string | null) => {
    const rest = q
      .split(/\s+/)
      .filter((w) => w && !w.toLowerCase().startsWith(`${key}:`))
      .join(' ');
    go({ q: value ? `${rest} ${key}:${value.includes(' ') ? `"${value}"` : value}`.trim() : rest, p: null });
  };
  const setState_ = (value: string | null) => {
    const rest = q
      .split(/\s+/)
      .filter((w) => w && w !== 'is:open' && w !== 'is:closed')
      .join(' ');
    go({ q: value ? `${rest} ${value}`.trim() : rest, p: null });
  };

  const searchKinds: SearchKindCount[] = KINDS.map((k) => ({
    ...k,
    total: counts[k.name] ?? 0,
    mode: (counts[k.name] ?? 0) >= MAX_RESULTS ? CountMode.LowerBound : CountMode.Exact,
    final: k.name === 'code' || counts[k.name] != null,
    error: false,
  }));
  const sortItems: SortItem[] = kind === 'repositories' ? RepoSortItems : kind === 'users' ? UserSortItems : IssueSortItems;
  const words = queryWords(q);
  const langMatch = q.match(/\blanguage:("[^"]+"|\S+)/i)?.[1]?.replace(/"/g, '');
  const stateMatch = q.match(/\bis:(open|closed)\b/)?.[0];

  const response: SearchResponse = {
    errors: [],
    elapsed_millis: state.status === 'ok' ? state.ms : 0,
    result_count: state.status === 'ok' ? state.data.total_count : 0,
    query_id: '',
    page_count: state.status === 'ok' ? Math.ceil(Math.min(state.data.total_count, MAX_RESULTS) / PER_PAGE) : 0,
    page,
    facets: [],
    logged_in: true,
    sign_in_path: '/login',
  };

  return (
    <div className={styles.page}>
      <aside className={styles.facets} aria-label="Filter by">
        <h2 className={styles.filtersTitle}>Filter by</h2>
        <div className={styles.facetsContainer}>
          <ActionList>
            <TypeGroup isLoadingCounters={Object.keys(counts).length < KINDS.length - 1} selectedType={kind} isMobile={false} searchKinds={searchKinds} />
          </ActionList>
          {kind === 'repositories' || kind === 'code' ? (
            <>
              <ActionList.Divider className={styles.divider} />
              <h3 className={styles.groupTitle}>Languages</h3>
              <ActionList>
                {LANGUAGES.slice(0, 8).map((l) => (
                  <ActionList.Item key={l} active={langMatch?.toLowerCase() === l.toLowerCase()} onSelect={() => setQualifier('language', langMatch?.toLowerCase() === l.toLowerCase() ? null : l)}>
                    <ActionList.LeadingVisual>
                      <span className={styles.languageDot} style={{ backgroundColor: languageColor(l) ?? 'var(--bgColor-attention-emphasis)' }} />
                    </ActionList.LeadingVisual>
                    {l}
                  </ActionList.Item>
                ))}
              </ActionList>
            </>
          ) : null}
          <ActionList.Divider className={styles.divider} />
          <h3 className={styles.groupTitle}>Advanced</h3>
          <ul className={styles.qualifiers}>
            <li>
              <code>owner:</code> <span>repositories of a user or organization</span>
            </li>
            <li>
              <code>repo:</code> <span>within one repository</span>
            </li>
            <li>
              <code>language:</code> <span>by primary language</span>
            </li>
            <li>
              <code>stars:&gt;10</code> <span>by star count</span>
            </li>
            <li>
              <code>is:open</code> <span>issue and pull request state</span>
            </li>
            <li>
              <code>author:</code> <span>issues and pull requests by a user</span>
            </li>
          </ul>
        </div>
      </aside>

      <main className={styles.main}>
        <form
          role="search"
          className={styles.searchForm}
          onSubmit={(e) => {
            e.preventDefault();
            go({ q: draft.trim(), p: null });
          }}
        >
          <TextInput block size="large" leadingVisual={SearchIcon} aria-label="Search GitVault" placeholder="Search GitVault" value={draft} onChange={(e) => setDraft(e.target.value)} />
        </form>

        {!q ? (
          <Blankslate spacious>
            <Blankslate.Visual>
              <SearchIcon size={24} />
            </Blankslate.Visual>
            <Blankslate.Heading>Search repositories, issues, pull requests and users</Blankslate.Heading>
            <Blankslate.Description>Type a query above. Qualifiers such as owner:, language: and is:open narrow the results.</Blankslate.Description>
          </Blankslate>
        ) : (
          <>
            <div className={styles.subHeader}>
              <h2 className={styles.count}>
                {kind === 'code' ? (
                  'Code'
                ) : state.status === 'ok' ? (
                  <>
                    {state.data.total_count >= MAX_RESULTS ? `${MAX_RESULTS}+` : state.data.total_count.toLocaleString()} {state.data.total_count === 1 ? 'result' : 'results'} <span className={styles.ms}>({state.ms} ms)</span>
                  </>
                ) : (
                  ' '
                )}
              </h2>
              <div className={styles.controls}>
                {kind === 'repositories' ? (
                  <SearchDropdown
                    title="Language"
                    inputLabel="Filter languages"
                    allowNoneOption
                    items={LANGUAGES.map((l) => ({ id: l, text: l }))}
                    selectedItem={langMatch ? { id: langMatch, text: langMatch } : undefined}
                    onSelect={(item: SearchDropdownItem) => setQualifier('language', item.id || null)}
                  />
                ) : null}
                {kind === 'issues' || kind === 'pullrequests' ? (
                  <SearchDropdown
                    title="State"
                    inputLabel="Filter states"
                    allowNoneOption
                    items={STATES}
                    selectedItem={STATES.find((x) => x.id === stateMatch)}
                    onSelect={(item: SearchDropdownItem) => setState_(item.id || null)}
                  />
                ) : null}
                {kind !== 'code' ? <SortMenu sortItems={sortItems} onlyGroup={false} /> : null}
              </div>
            </div>

            {kind === 'code' ? (
              <div className={styles.box}>
                <Blankslate spacious>
                  <Blankslate.Visual>
                    <CodeIcon size={24} />
                  </Blankslate.Visual>
                  <Blankslate.Heading>Code search is not available</Blankslate.Heading>
                  <Blankslate.Description>This server does not index code yet. Search repositories, issues, pull requests or users instead.</Blankslate.Description>
                </Blankslate>
              </div>
            ) : state.status === 'loading' || state.status === 'idle' ? (
              <div className={styles.loading}>
                <Spinner />
              </div>
            ) : state.status === 'error' ? (
              <ErrorBox error={state.error} />
            ) : state.data.items.length === 0 ? (
              <div className={styles.box}>
                <Blankslate spacious>
                  <Blankslate.Visual>
                    <SearchIcon size={24} />
                  </Blankslate.Visual>
                  <Blankslate.Heading>Your search did not match any {KINDS.find((k) => k.name === kind)?.readableNamePlural}</Blankslate.Heading>
                  <Blankslate.Description>Try one of the tips below to find more {KINDS.find((k) => k.name === kind)?.readableNamePlural}: check the spelling, use fewer qualifiers or search another type.</Blankslate.Description>
                </Blankslate>
              </div>
            ) : (
              <div className={styles.results}>
                {kind === 'repositories' ? (
                  <Repositories results={{ ...response, type: 'repositories', topics: null, results: (state.data.items as Parameters<typeof toRepositoryResult>[0][]).map((r) => toRepositoryResult(r, words)) }} />
                ) : kind === 'users' ? (
                  <Users results={{ ...response, type: 'users', results: (state.data.items as Parameters<typeof toUserResult>[0][]).map((u) => toUserResult(u, words, user?.login)) }} />
                ) : kind === 'issues' ? (
                  <Issues results={{ type: 'issues', results: (state.data.items as Parameters<typeof toIssueResult>[0][]).map((i) => toIssueResult(i, words)) }} />
                ) : (
                  <PullRequests results={{ type: 'pullrequests', results: (state.data.items as Parameters<typeof toIssueResult>[0][]).map((i) => toIssueResult(i, words)) }} />
                )}
              </div>
            )}

            {state.status === 'ok' && response.page_count > 1 ? (
              <div className={styles.pagination}>
                <Pagination
                  pageCount={response.page_count}
                  currentPage={page}
                  hrefBuilder={(n) => `/search?${new URLSearchParams({ ...Object.fromEntries(params), p: String(n) }).toString()}`}
                  onPageChange={(e, n) => {
                    e.preventDefault();
                    window.scrollTo({ top: 0 });
                    go({ p: n > 1 ? String(n) : null });
                  }}
                />
              </div>
            ) : null}
          </>
        )}
      </main>
    </div>
  );
}
