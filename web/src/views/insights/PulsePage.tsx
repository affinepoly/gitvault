/**
 * Pulse (`#/{owner}/{repo}/pulse?period=`), after the legacy packages/repos-pulse/routes/Pulse.tsx:
 * header with the range and period menu, Overview, Summary + Top committers, then releases,
 * merged / opened pull requests, closed / opened issues and unresolved conversations.
 *
 * Data: legacy fetched three Rails-only JSON paths per period; here `loadPulse` (src/api/insights.ts)
 * aggregates `/pulls`, `/issues`, `/releases`, `/commits` and `/compare`. Lists the server does not
 * serve yet leave their sections empty, with a calm note.
 */
import { Stack } from '@primer/react';
import { useApi } from '../../app/ApiContext';
import { comparePath, releasesPath, repoPath } from '../../app/paths';
import { loadPulse } from '../../api/insights';
import { useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { PulsePeriodProvider, PeriodMap, usePulsePeriod } from '../../legacy/repos-pulse/contexts/PulsePeriodContext';
import { PulseHeader } from '../../legacy/repos-pulse/components/PulseHeader';
import { PulseOverview, SkeletonLoaderOverview } from '../../legacy/repos-pulse/components/PulseOverview';
import { PulseSummary } from '../../legacy/repos-pulse/components/PulseSummary';
import { IssueSection, PullRequestSection, Releases, UnresolvedConversations } from '../../legacy/repos-pulse/components/Sections';

function PulseContent() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const { selectedPeriod } = usePulsePeriod();
  const period = PeriodMap[selectedPeriod];
  const base = repoPath(loc);
  const state = useAsync(
    () =>
      loadPulse(api, loc.owner, loc.repo, repo.default_branch, period, {
        issue: (n) => `#${base}/issues/${n}`,
        pull: (n) => `#${base}/pull/${n}`,
        release: () => `#${releasesPath(loc)}`,
        compare: (a, b) => `#${comparePath(loc, a, b)}`,
      }),
    [api, loc.owner, loc.repo, repo.default_branch, period],
  );
  const data = state.status === 'ok' ? state.data : null;
  const o = data?.overview;
  const error = state.status === 'error' ? 'There was an error fetching the data' : undefined;

  return (
    <Stack gap="condensed">
      <PulseHeader rangeLabel={o?.rangeLabel ?? ' '} loaded={!!o} />
      {o ? <PulseOverview overviewData={o} repoHref={`#${base}`} /> : <SkeletonLoaderOverview />}
      <PulseSummary owner={loc.owner} repo={loc.repo} committerData={data?.committers ?? []} diffstatSummary={data?.diffstat ?? null} loaded={state.status !== 'loading'} error={error} />
      {o ? (
        <>
          <Releases peopleCount={o.numAuthorsReleases} releases={o.releases} />
          <PullRequestSection type="merged" peopleCount={o.numAuthorsMergedPulls} pullRequests={o.mergedPulls} />
          <PullRequestSection type="opened" peopleCount={o.numAuthorsNewPulls} pullRequests={o.newPulls} />
          <IssueSection type="closed" peopleCount={o.numAuthorsClosedIssues} issues={o.closedIssues} />
          <IssueSection type="opened" peopleCount={o.numAuthorsNewIssues} issues={o.newIssues} />
          <UnresolvedConversations conversations={o.discussions} />
        </>
      ) : null}
      {data?.missing.length ? (
        <p className="color-fg-muted text-small mt-3">
          Not available yet on this server: {data.missing.join(', ')}. The matching sections stay empty.
        </p>
      ) : null}
    </Stack>
  );
}

export function PulsePage() {
  return (
    <PulsePeriodProvider>
      <PulseContent />
    </PulsePeriodProvider>
  );
}
