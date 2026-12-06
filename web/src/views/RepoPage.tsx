import { useEffect } from 'react';
import { Link, useParams, useSearchParams } from 'react-router-dom';
import { useApi } from '../app/ApiContext';
import { repoPath, type Tab } from '../app/paths';
import { Async, useAsync } from '../components/common';
import { Icon, type IconName } from '../components/Icon';
import type { Repo } from '../api';
import { CodeView } from './CodeView';
import { BranchesView } from './BranchesView';
import { RefsView } from './RefsView';
import { CompareView } from './CompareView';
import { ReleasesView } from './ReleasesView';

const TABS: [Tab, string, IconName][] = [
  ['code', 'Code', 'code'],
  ['branches', 'Branches', 'git-branch'],
  ['refs', 'Refs', 'tag'],
  ['compare', 'Compare', 'git-compare'],
  ['releases', 'Releases', 'tag'],
];

export interface ViewProps {
  id: string;
  repo: Repo;
  params: URLSearchParams;
}

export function RepoPage() {
  const { id = '', tab: rawTab } = useParams();
  const [params] = useSearchParams();
  const tab: Tab = TABS.some(([k]) => k === rawTab) ? (rawTab as Tab) : 'code';
  const { api } = useApi();
  const state = useAsync(() => api.repo(id), [api, id]);
  return (
    <Async state={state} label="Loading repository…">
      {(repo) => (
        <>
          <RepoHeader id={id} repo={repo} tab={tab} />
          <section aria-live="polite">
            <TabView tab={tab} id={id} repo={repo} params={params} />
          </section>
        </>
      )}
    </Async>
  );
}

function TabView({ tab, ...props }: ViewProps & { tab: Tab }) {
  switch (tab) {
    case 'branches':
      return <BranchesView {...props} />;
    case 'refs':
      return <RefsView {...props} />;
    case 'compare':
      return <CompareView {...props} />;
    case 'releases':
      return <ReleasesView {...props} />;
    default:
      return <CodeView {...props} />;
  }
}

/** Repository header in the legacy repo-layout / code-view-header look: title, visibility, description, underline tabs. */
function RepoHeader({ id, repo, tab }: { id: string; repo: Repo; tab: Tab }) {
  useEffect(() => {
    document.title = `${repo.full_name} · GitVault`;
  }, [repo.full_name]);
  const isPrivate = repo.private || repo.visibility === 'private';
  const visibility = repo.visibility ?? (repo.private ? 'private' : 'public');
  const [owner, ...rest] = repo.full_name.split('/');
  return (
    <div className="repo-head">
      <h1 className="repo-title">
        <Icon name={isPrivate ? 'lock' : 'repo'} />
        {rest.length ? <span>{owner} / </span> : null}
        <strong>{rest.length ? rest.join('/') : repo.full_name}</strong>
        <span className="Label">{visibility.charAt(0).toUpperCase() + visibility.slice(1)}</span>
      </h1>
      {repo.description ? <p className="repo-desc">{repo.description}</p> : null}
      <nav className="UnderlineNav" aria-label="Repository">
        {TABS.map(([k, label, ic]) => (
          <Link key={k} to={repoPath(id, k)} aria-current={k === tab ? 'page' : undefined}>
            <Icon name={ic} />
            {label}
          </Link>
        ))}
      </nav>
    </div>
  );
}
