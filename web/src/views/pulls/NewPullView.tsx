/**
 * New pull request page (`/{owner}/{repo}/pull/new?base=&head=`), the legacy pull request
 * composer (legacy/pull-request-composer) over the repository's branches and the comparison.
 *
 * Data: `GET …/branches` and tags (ref selectors), `GET …/compare/{base}...{head}` (commits,
 * files, ahead/behind), `…/labels`, `…/assignees`; on submit `POST …/pulls`, then
 * `PATCH …/issues/{n}` (labels, assignees) and `POST …/pulls/{n}/requested_reviewers` when chosen.
 */
import { Spinner } from '@primer/react';
import { useEffect, useState } from 'react';
import { Navigate, useNavigate, useSearchParams } from 'react-router-dom';

import { updateIssue } from '../../api/issues';
import { createPull, requestReviewers } from '../../api/pulls';
import type { Comparison } from '../../api/types';
import { useApi } from '../../app/ApiContext';
import { ErrorBox } from '../../components/common';
import { PullRequestComposer } from '../../legacy/pull-request-composer/PullRequestComposer';
import { RefSelector } from '../../legacy/ref-selector/RefSelector';
import { useCurrentRepo } from '../../repos/RepoContext';
import { loadRefs, type RepoRefs } from '../../repos/use-refs';
import { ChangedFiles, CommitGroups } from '../CompareView';
import { useFilterData } from '../issues/IssuesListView';
import { href, issuePath, newPullPath, pullPath, userPath } from '../issues/paths';
import { defaultPullTitle } from './pull-state';
import { useLoginPath } from '../../app/useLoginPath';
import { arr } from '../../api/shape';

export function NewPullView() {
  const loginHere = useLoginPath();
  const { loc, repo: repoInfo } = useCurrentRepo();
  const { owner, repo } = loc;
  const { api, user } = useApi();
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const base = params.get('base') || repoInfo.default_branch;
  const [refs, setRefs] = useState<RepoRefs>();
  const [cmp, setCmp] = useState<Comparison | null>(null);
  const [error, setError] = useState<unknown>();
  const filterData = useFilterData(owner, repo);
  const head = params.get('head') || refs?.branches.find((b) => b.name !== base)?.name || base;

  useEffect(() => {
    loadRefs(api, loc).then(setRefs, setError);
  }, [api, loc]);

  useEffect(() => {
    setCmp(null);
    if (!head || head === base) return;
    let live = true;
    api.compare(loc, base, head).then(
      (c) => live && setCmp(c),
      () => live && setCmp(null),
    );
    return () => {
      live = false;
    };
  }, [api, loc, base, head]);

  if (!user) return <Navigate to={loginHere} replace />;
  if (error) return <div className="container-xl px-3 py-4"><ErrorBox error={error} /></div>;
  if (!refs) {
    return (
      <div className="p-6 d-flex flex-justify-center" aria-busy="true">
        <Spinner size="large" />
      </div>
    );
  }

  const selector = (current: string, other: (r: string) => string, id: string, label: string) => (
    <RefSelector currentCommitish={current} defaultBranch={repoInfo.default_branch} refs={{ branches: refs.branches, tags: [] }} selectedRefType="branch" getHref={other} size="small" idEnding={id} ariaLabel={label} />
  );
  const ahead = cmp?.ahead_by ?? 0;
  const summary =
    head === base ? (
      <span className="fgColor-muted f6 ml-2">Choose different branches to compare.</span>
    ) : cmp ? (
      <span className={`f6 ml-2 ${ahead ? 'fgColor-success' : 'fgColor-muted'}`}>
        {ahead ? `${ahead} ${ahead === 1 ? 'commit' : 'commits'} ahead` : `${base} is up to date with all commits from ${head}.`}
      </span>
    ) : null;

  return (
    <PullRequestComposer
      key={`${base}...${head}`}
      baseRepositoryOwner={owner}
      baseRepositoryName={repo}
      baseBranch={base}
      headBranch={head}
      baseSelector={selector(base, (r) => newPullPath(owner, repo, r, head), 'composer-base', 'Change base branch')}
      headSelector={selector(head, (r) => newPullPath(owner, repo, base, r), 'composer-head', 'Change compare branch')}
      comparisonSummary={summary}
      defaultTitle={defaultPullTitle(head, arr(cmp?.commits))}
      canSubmit={head !== base && ahead > 0}
      users={(filterData?.users ?? []).map((u) => ({ login: u.login, avatarUrl: u.avatar_url ?? '' }))}
      labels={filterData?.labels ?? []}
      commitCount={cmp ? arr(cmp.commits).length : undefined}
      commitsPanel={cmp && arr(cmp.commits).length ? <CommitGroups loc={loc} commits={arr(cmp.commits)} /> : <p className="color-fg-muted p-3">No commits.</p>}
      changesPanel={cmp?.files?.length ? <ChangedFiles files={cmp.files} /> : <p className="color-fg-muted p-3">No changes.</p>}
      issueHref={(n) => href(issuePath(owner, repo, n))}
      userHref={(l) => href(userPath(l))}
      onSubmit={async (d) => {
        const pull = await createPull(api, owner, repo, { title: d.title, body: d.body || undefined, base, head, draft: d.draft });
        if (d.labels.length || d.assignees.length) await updateIssue(api, owner, repo, pull.number, { labels: d.labels, assignees: d.assignees }).catch(() => undefined);
        if (d.reviewers.length) await requestReviewers(api, owner, repo, pull.number, d.reviewers).catch(() => undefined);
        void navigate(pullPath(owner, repo, pull.number));
      }}
    />
  );
}
