/**
 * Commits (`graphs/commit-activity`) and Code frequency (`graphs/code-frequency`): load
 * `GET /repos/{o}/{r}/stats/{commit_activity,code_frequency}` (202 polled by fetchStats) and
 * render the ported legacy charts. Loading shows the legacy "Crunching the latest data" text;
 * 204 the legacy empty states; 202 after the retries a calm "still computing" note; 404 the
 * "not available yet" blankslate.
 */
import { GraphIcon } from '@primer/octicons-react';
import { Banner } from '@primer/react';
import type { ReactNode } from 'react';
import { useApi } from '../../app/ApiContext';
import { fetchStats, type CodeFrequencyWeek, type CommitActivityWeek, type StatsKind, type StatsResult } from '../../api/insights';
import { ErrorBox, useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { CodeFrequency } from '../../legacy/repos-code-frequency/CodeFrequency';
import { CommitActivity, NoCommitActivity } from '../../legacy/repos-commit-activity/CommitActivity';
import { Crunching, Skeleton } from '../../legacy/repos-contributors-chart/Index';
import { isNotServed, NotAvailableYet } from '../repo-tabs/Unavailable';

function useStats<T>(kind: StatsKind) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  return useAsync(() => fetchStats<T>(api, loc.owner, loc.repo, kind), [api, loc.owner, loc.repo, kind]);
}

function StatsState<T>({ state, what, empty, children }: { state: ReturnType<typeof useStats<T>>; what: string; empty: ReactNode; children: (data: T) => ReactNode }) {
  if (state.status === 'loading')
    return (
      <>
        <Skeleton />
        <Crunching />
      </>
    );
  if (state.status === 'error') return isNotServed(state.error) ? <NotAvailableYet what={what} icon={GraphIcon} /> : <ErrorBox error={state.error} />;
  const r: StatsResult<T> = state.data;
  if (r.status === 'computing')
    return (
      <Banner variant="info" title="Graph is being computed" hideTitle>
        <Banner.Description>These statistics are still being computed. Reload the page in a moment.</Banner.Description>
      </Banner>
    );
  if (r.status === 'empty') return <>{empty}</>;
  return <>{children(r.data)}</>;
}

export function CommitActivityPage() {
  const { loc } = useCurrentRepo();
  const state = useStats<CommitActivityWeek[]>('commit_activity');
  return (
    <StatsState state={state} what="Commit activity" empty={<NoCommitActivity />}>
      {(weeks) => <CommitActivity owner={loc.owner} repo={loc.repo} weeks={weeks} />}
    </StatsState>
  );
}

export function CodeFrequencyPage() {
  const { loc } = useCurrentRepo();
  const state = useStats<CodeFrequencyWeek[]>('code_frequency');
  return (
    <StatsState state={state} what="Code frequency" empty={<p className="text-center p-3">Data is unusable</p>}>
      {(data) => <CodeFrequency owner={loc.owner} repo={loc.repo} data={data} />}
    </StatsState>
  );
}
