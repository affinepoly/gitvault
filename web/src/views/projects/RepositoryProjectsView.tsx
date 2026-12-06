/**
 * Repository Projects tab (`#/{owner}/{repo}/projects[/templates]?state=&q=&sort=`): the ported legacy
 * repository-projects page (src/legacy/repository-projects) fed by `GET /repos/{o}/{r}/projectsV2`.
 * That endpoint is not served yet (mocked in dev); a 404 shows the calm "not available yet" state.
 * Filtering, counts and sorting are done client-side (`filterProjects`), as the legacy server did.
 */
import { TableIcon } from '@primer/octicons-react';
import { useMemo, useState } from 'react';

import { useApi } from '../../app/ApiContext';
import { filterProjects, listRepoProjects, unlinkRepoProject, type ProjectV2 } from '../../api/projects';
import { useAsync } from '../../components/common';
import { RepositoryProjectsPage, useProjectListParams, type ProjectsResult } from '../../legacy/repository-projects/RepositoryProjectsPage';
import type { Project } from '../../legacy/repository-projects/types';
import { useCurrentRepo } from '../../repos/RepoContext';
import { NotAvailableYet, isNotServed } from '../repo-tabs/Unavailable';
import { ErrorBox } from '../../components/common';
import { projectPath } from './paths';

export function RepositoryProjectsView() {
  const { api, user } = useApi();
  const { loc } = useCurrentRepo();
  const [reload, setReload] = useState(0);
  const [unlinkError, setUnlinkError] = useState<unknown>(null);
  const state = useAsync(() => listRepoProjects(api, loc.owner, loc.repo), [api, loc.owner, loc.repo, reload]);
  const params = useProjectListParams();

  const result = useMemo<ProjectsResult | undefined>(() => {
    if (state.status !== 'ok') return undefined;
    const r = filterProjects(state.data, { state: params.state, query: params.query, sort: params.sort, templates: params.isTemplatesView });
    return {
      projects: r.projects.map((p) => toRow(p, loc, !!user)),
      openCount: r.openCount,
      closedCount: r.closedCount,
      showTemplatesIndex: state.data.some((p) => p.is_template),
      viewerCanPush: !!user,
    };
  }, [state, params.state, params.query, params.sort, params.isTemplatesView, loc, user]);

  if (state.status === 'error' && isNotServed(state.error))
    return (
      <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
        <NotAvailableYet what="Projects" icon={TableIcon}>
          This GitVault server does not list the projects linked to a repository yet.
        </NotAvailableYet>
      </div>
    );

  const onUnlink = (p: Project) => {
    setUnlinkError(null);
    unlinkRepoProject(api, loc.owner, loc.repo, p.id).then(
      () => setReload((n) => n + 1),
      (e: unknown) => setUnlinkError(e),
    );
  };

  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 pb-4">
      {unlinkError ? (
        <div className="mt-3">
          <ErrorBox error={unlinkError} />
        </div>
      ) : null}
      <RepositoryProjectsPage result={result} isError={state.status === 'error'} onUnlinkProject={onUnlink} />
      {state.status === 'error' ? <ErrorBox error={state.error} /> : null}
    </div>
  );
}

function toRow(p: ProjectV2, loc: { owner: string; repo: string }, signedIn: boolean): Project {
  return {
    id: p.id,
    number: p.number,
    title: p.title ?? 'Untitled project',
    shortDescription: p.short_description,
    url: `#${projectPath(loc, p.number)}`,
    public: p.public,
    updatedAt: p.updated_at,
    viewerCanWrite: signedIn,
    viewerCanCopy: false,
    viewerCanCopyAsTemplate: false,
    owner: p.owner?.login ?? loc.owner,
    projectOwnerIsOrganization: p.owner?.type === 'Organization',
  };
}
