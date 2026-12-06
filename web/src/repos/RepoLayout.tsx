import {
  CodeIcon,
  GearIcon,
  GitPullRequestIcon,
  GraphIcon,
  IssueOpenedIcon,
  PlayIcon,
  BookIcon,
  ShieldIcon,
  TableIcon,
} from '@primer/octicons-react';
import { useEffect, useMemo } from 'react';
import { Outlet, useLocation, useParams } from 'react-router-dom';
import { PageSuspense } from '../components/lazy';

import { useApi } from '../app/ApiContext';
import { ownerPath, repoPath, repoTabPath, type RepoLoc } from '../app/paths';
import { Async, useAsync } from '../components/common';
import { useShellHeader, type LocalNavTab, type ShellHeader } from '../shell/ShellContext';
import type { Repo } from '../api';
import { RepoCtx } from './RepoContext';
import { loadRefs } from './use-refs';

/**
 * Repository tabs, in the legacy order (repository `localNavigation` payload). Tabs without a
 * page yet link to a placeholder; features replace it by registering a route (see routes.tsx).
 */
function repoTabs(loc: RepoLoc, repo: Repo): LocalNavTab[] {
  const tabs: LocalNavTab[] = [
    { id: 'code', label: 'Code', href: repoPath(loc), icon: CodeIcon },
    { id: 'issues', label: 'Issues', href: repoTabPath(loc, 'issues'), icon: IssueOpenedIcon, count: repo.open_issues_count || null },
    { id: 'pull-requests', label: 'Pull requests', href: repoTabPath(loc, 'pulls'), icon: GitPullRequestIcon },
    { id: 'actions', label: 'Actions', href: repoTabPath(loc, 'actions'), icon: PlayIcon },
    { id: 'projects', label: 'Projects', href: repoTabPath(loc, 'projects'), icon: TableIcon },
    { id: 'wiki', label: 'Wiki', href: repoTabPath(loc, 'wiki'), icon: BookIcon },
    { id: 'security', label: 'Security', href: repoTabPath(loc, 'security'), icon: ShieldIcon },
    { id: 'insights', label: 'Insights', href: repoTabPath(loc, 'pulse'), icon: GraphIcon },
  ];
  if (repo.has_issues === false) tabs.splice(1, 1);
  if (repo.has_wiki === false) tabs.splice(tabs.findIndex((t) => t.id === 'wiki'), 1);
  if (repo.permissions?.admin) tabs.push({ id: 'settings', label: 'Settings', href: repoTabPath(loc, 'settings'), icon: GearIcon });
  return tabs;
}

/** Tab owning a sub-path; Code also owns tree, blob, branches, refs, compare, releases and commits (as in the legacy app). */
const TAB_OF: Record<string, string> = { issues: 'issues', pulls: 'pull-requests', pull: 'pull-requests', actions: 'actions', projects: 'projects', wiki: 'wiki', security: 'security', pulse: 'insights', graphs: 'insights', network: 'insights', forks: 'insights', community: 'insights', settings: 'settings' };

export function RepoLayout() {
  const { owner = '', repo: name = '' } = useParams();
  const loc = useMemo(() => ({ owner, repo: name }), [owner, name]);
  const { api } = useApi();
  const state = useAsync(() => {
    // Branches and tags are needed by every code page: load them alongside the repository.
    void loadRefs(api, loc).catch(() => {});
    return api.repo(loc);
  }, [api, loc]);
  return (
    <Async state={state} label="Loading repository…">
      {(repo) => <RepoFrame loc={loc} repo={repo} />}
    </Async>
  );
}

function RepoFrame({ loc, repo }: { loc: RepoLoc; repo: Repo }) {
  const { pathname } = useLocation();
  const sub = pathname.slice(repoPath(loc).length).split('/')[1] ?? '';
  const selectedTab = TAB_OF[sub] ?? 'code';
  const header = useMemo<ShellHeader>(
    () => ({
      crumbs: [
        { label: loc.owner, href: ownerPath(loc.owner), type: 'user' },
        { label: loc.repo, href: repoPath(loc), type: 'repository' },
      ],
      localNavigation: repoTabs(loc, repo),
      selectedTab,
    }),
    [loc, repo, selectedTab],
  );
  useShellHeader(header);
  useEffect(() => {
    document.title = `${repo.full_name}${repo.description ? `: ${repo.description}` : ''} · GitVault`;
  }, [repo.full_name, repo.description]);
  const value = useMemo(() => ({ loc, repo }), [loc, repo]);
  return (
    <RepoCtx value={value}>
      {/* Lazily loaded tab pages show the shared loading state below the repository header. */}
      <PageSuspense>
        <Outlet />
      </PageSuspense>
    </RepoCtx>
  );
}
