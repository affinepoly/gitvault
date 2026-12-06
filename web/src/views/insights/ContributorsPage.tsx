/**
 * Contributors (`#/{owner}/{repo}/graphs/contributors?from=&to=&selectedMetric=`): loads
 * `GET /repos/{o}/{r}/stats/contributors` and renders the ported legacy page
 * (src/legacy/repos-contributors-chart/Index.tsx). 404: calm "not available yet".
 */
import { PeopleIcon } from '@primer/octicons-react';
import { useCallback } from 'react';
import { useApi } from '../../app/ApiContext';
import { ownerPath, repoPath } from '../../app/paths';
import { fetchStats, type ContributorStats } from '../../api/insights';
import { useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { Index } from '../../legacy/repos-contributors-chart/Index';
import { RangeSelectionProvider } from '../../legacy/repos-contributors-chart/RangeSelection';
import { isNotServed, NotAvailableYet } from '../repo-tabs/Unavailable';
import { ErrorBox } from '../../components/common';

export function ContributorsPage() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const state = useAsync(() => fetchStats<ContributorStats[]>(api, loc.owner, loc.repo, 'contributors'), [api, loc.owner, loc.repo]);
  const userHref = useCallback((login: string) => `#${ownerPath(login)}`, []);
  if (state.status === 'error')
    return isNotServed(state.error) ? <NotAvailableYet what="Contributor statistics" icon={PeopleIcon} /> : <ErrorBox error={state.error} />;
  return (
    <RangeSelectionProvider>
      <Index result={state.status === 'ok' ? state.data : null} defaultBranch={repo.default_branch} repoHref={`#${repoPath(loc)}`} userHref={userHref} />
    </RangeSelectionProvider>
  );
}
