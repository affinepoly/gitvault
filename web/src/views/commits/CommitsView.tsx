/*
 * Commit history (`/{owner}/{repo}/commits/{ref}[/{path}]?author=&page=`), after the legacy
 * packages/commits routes/Commits.tsx: Layout (PageLayout header "Commits" with a divider),
 * ListHeader (ref selector, or "History for {path} on {ref}" breadcrumbs, and the user filter),
 * the commit list grouped by day (CommitGroups, shared with the compare page), the Previous /
 * Next pagination (Pagination.tsx, Primer Pagination without page numbers) and the blank state
 * (shared/CommitsBlankState.tsx).
 * Changes: data from `GET /repos/{o}/{r}/commits?sha=&path=&author=&per_page=35&page=` (page
 * numbers from the Link header instead of cursors); the user selector lists the authors of the
 * loaded page plus "View commits for all users"; Copilot recap and the date picker are dropped.
 */
import { GitCommitIcon, PersonIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, BranchName, Breadcrumbs, PageLayout, Pagination } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { useEffect, useMemo } from 'react';
import { Link, useParams, useSearchParams } from 'react-router-dom';

import type { Commit } from '../../api';
import { parseLinks, qs, repoBase, request } from '../../api/http';
import { useApi } from '../../app/ApiContext';
import { commitsPath, splitRefPath, treePath, type RepoLoc } from '../../app/paths';
import { Async, useAsync } from '../../components/common';
import { RefSelector } from '../../legacy/ref-selector/RefSelector';
import { useCurrentRepo } from '../../repos/RepoContext';
import { loadRefs, refNames, type RepoRefs } from '../../repos/use-refs';
import { UserAvatar } from '../../shell/UserAvatar';
import { CommitGroups } from '../CompareView';
import { COMMITS_PER_PAGE, commitsHref } from './commit-helpers';

interface Page {
  refs: RepoRefs;
  ref: string;
  path: string;
  commits: Commit[];
  next?: number;
  prev?: number;
}

export function CommitsView() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const splat = useParams()['*'] ?? '';
  const [params] = useSearchParams();
  const author = params.get('author') ?? '';
  const page = Math.max(1, Number(params.get('page')) || 1);

  useEffect(() => {
    document.title = `Commits · ${loc.owner}/${loc.repo}`;
  }, [loc]);

  const state = useAsync<Page>(async () => {
    const refs = await loadRefs(api, loc);
    const split = splat ? splitRefPath(splat, refNames(refs)) : { ref: repo.default_branch, path: '' };
    const ref = split.ref || repo.default_branch;
    const { data, headers } = await request<Commit[]>(
      api,
      'GET',
      `${repoBase(loc.owner, loc.repo)}/commits${qs({ sha: ref, path: split.path, author, per_page: COMMITS_PER_PAGE, page })}`,
    );
    const links = parseLinks(headers.get('Link'));
    return { refs, ref, path: split.path, commits: data, next: links.next, prev: links.prev ?? (page > 1 ? page - 1 : undefined) };
  }, [api, loc, splat, author, page, repo.default_branch]);

  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <PageLayout rowGap="none" padding="none" containerWidth="full">
        <PageLayout.Header divider="line" className="mb-3">
          <div className="d-flex flex-items-center flex-justify-between">
            <h1 className="f2 text-normal pb-2" id="commits-pagehead">
              Commits
            </h1>
          </div>
        </PageLayout.Header>
        <PageLayout.Content as="div">
          <Async state={state} label="Loading commits…">
            {(p) => (
              <>
                <ListHeader loc={loc} defaultBranch={repo.default_branch} page={p} author={author} params={params} />
                {p.commits.length === 0 ? (
                  <Blankslate border spacious>
                    <Blankslate.Visual>
                      <GitCommitIcon size="medium" />
                    </Blankslate.Visual>
                    <Blankslate.Heading>No commits history</Blankslate.Heading>
                    <Blankslate.Description>There isn&apos;t any commit history to show here.</Blankslate.Description>
                  </Blankslate>
                ) : (
                  <>
                    <CommitGroups loc={loc} commits={p.commits} />
                    <CommitsPagination base={commitsPath(loc, p.ref, p.path)} params={params} page={page} prev={p.prev} next={p.next} />
                  </>
                )}
              </>
            )}
          </Async>
        </PageLayout.Content>
      </PageLayout>
    </div>
  );
}

function ListHeader({ loc, defaultBranch, page, author, params }: { loc: RepoLoc; defaultBranch: string; page: Page; author: string; params: URLSearchParams }) {
  const { ref, path, refs, commits } = page;
  const base = commitsPath(loc, ref, path);
  const refLabel = /^[0-9a-f]{40}$/i.test(ref) ? ref.slice(0, 7) : ref;
  const authors = useMemo(() => {
    const seen = new Map<string, string | undefined>();
    for (const c of commits) if (c.author?.login && !seen.has(c.author.login)) seen.set(c.author.login, c.author.avatar_url);
    return [...seen];
  }, [commits]);
  const parts = path ? path.split('/') : [];
  return (
    <div className="d-flex flex-items-center flex-justify-between mb-3" style={{ gap: 'var(--base-size-8)' }}>
      {path ? (
        <div className="d-flex flex-items-center">
          <div className="d-flex flex-items-baseline flex-column flex-sm-row">
            <h2 className="sr-only">Breadcrumbs</h2>
            <span className="fgColor-default no-wrap">History for</span>
            <Breadcrumbs className="ml-1">
              <Breadcrumbs.Item as={Link} to={commitsPath(loc, ref)}>
                {loc.repo}
              </Breadcrumbs.Item>
              {parts.map((part, i) => {
                const last = i === parts.length - 1;
                return (
                  <Breadcrumbs.Item key={i} as={Link} to={commitsPath(loc, ref, parts.slice(0, i + 1).join('/'))} selected={last} style={last ? { fontWeight: 'var(--base-text-weight-semibold)' } : undefined}>
                    {part}
                  </Breadcrumbs.Item>
                );
              })}
            </Breadcrumbs>
            <div className="no-wrap">
              <span className="mr-2 ml-0 ml-sm-2 fgColor-default">on</span>
              <BranchName as={Link} to={treePath(loc, ref)}>
                {refLabel}
              </BranchName>
            </div>
          </div>
        </div>
      ) : (
        <>
          <h2 className="sr-only">Branch selector</h2>
          <RefSelector
            currentCommitish={ref}
            defaultBranch={defaultBranch}
            refs={refs}
            selectedRefType={refs.tags.some((t) => t.name === ref) ? 'tag' : 'branch'}
            getHref={(r) => commitsPath(loc, r)}
            idEnding="commits"
          />
        </>
      )}
      <div className="d-flex flex-column flex-sm-row" style={{ gap: 'var(--base-size-8)' }}>
        <h2 className="sr-only">User selector</h2>
        <ActionMenu>
          <ActionMenu.Button leadingVisual={author ? () => <UserAvatar login={author} size={16} /> : PersonIcon}>
            {author || 'All users'}
          </ActionMenu.Button>
          <ActionMenu.Overlay width="medium">
            <ActionList selectionVariant="single" aria-label="Select a user">
              {authors.map(([login, avatar]) => (
                <ActionList.LinkItem key={login} as={Link} to={commitsHref(base, params, { author: login, page: null })} aria-current={login === author ? 'true' : undefined}>
                  <ActionList.LeadingVisual>
                    <UserAvatar login={login} src={avatar} size={16} />
                  </ActionList.LeadingVisual>
                  {login}
                </ActionList.LinkItem>
              ))}
              {author && !authors.some(([l]) => l === author) ? (
                <ActionList.Item disabled>
                  <ActionList.LeadingVisual>
                    <UserAvatar login={author} size={16} />
                  </ActionList.LeadingVisual>
                  {author}
                </ActionList.Item>
              ) : null}
              <ActionList.Divider />
              <ActionList.LinkItem as={Link} to={commitsHref(base, params, { author: null, page: null })}>
                View commits for all users
              </ActionList.LinkItem>
            </ActionList>
          </ActionMenu.Overlay>
        </ActionMenu>
      </div>
    </div>
  );
}

/** Previous / Next only, as legacy (page numbers mapped onto Primer Pagination with showPages off). */
function CommitsPagination({ base, params, page, prev, next }: { base: string; params: URLSearchParams; page: number; prev?: number; next?: number }) {
  if (!prev && !next) return null;
  const current = prev ? 2 : 1;
  const count = prev && next ? 3 : 2;
  const hrefBuilder = (n: number) => {
    if (n < current && prev) return commitsHref(base, params, { page: prev > 1 ? String(prev) : null });
    if (n > current && next) return commitsHref(base, params, { page: String(next) });
    return commitsHref(base, params, { page: page > 1 ? String(page) : null });
  };
  return <Pagination pageCount={count} currentPage={current} hrefBuilder={hrefBuilder} showPages={false} />;
}
