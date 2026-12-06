/**
 * Traffic (`#/{owner}/{repo}/graphs/traffic`): `GET /traffic/views?per=day`,
 * `/traffic/clones?per=day`, `/traffic/popular/referrers` and `/traffic/popular/paths`, rendered
 * by the ported legacy page (src/legacy/repos-traffic/Traffic.tsx). 404: "not available yet";
 * 403: the legacy push-access message.
 */
import { GraphIcon } from '@primer/octicons-react';
import { useApi } from '../../app/ApiContext';
import { popularPaths, popularReferrers, toTrafficPoints, trafficClones, trafficViews } from '../../api/insights';
import { useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { Traffic, transformPopularContent, transformReferringSites, transformTrafficData } from '../../legacy/repos-traffic/Traffic';
import { isNotServed, NotAvailableYet } from '../repo-tabs/Unavailable';

export function TrafficPage() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const state = useAsync(async () => {
    const [views, clones, referrers, paths] = await Promise.all([
      trafficViews(api, loc.owner, loc.repo),
      trafficClones(api, loc.owner, loc.repo),
      popularReferrers(api, loc.owner, loc.repo),
      popularPaths(api, loc.owner, loc.repo),
    ]);
    const v = { summary: { total: views.count, unique: views.uniques }, counts: toTrafficPoints(views.views) };
    const c = { summary: { total: clones.count, unique: clones.uniques }, counts: toTrafficPoints(clones.clones) };
    return {
      clones: transformTrafficData(c, { includeUnique: false }),
      cloners: transformTrafficData(c, { includeTotal: false }),
      views: transformTrafficData(v, { includeUnique: false }),
      visitors: transformTrafficData(v, { includeTotal: false }),
      referringSites: transformReferringSites(referrers),
      popularContent: transformPopularContent(paths),
    };
  }, [api, loc.owner, loc.repo]);

  if (state.status === 'error' && isNotServed(state.error)) return <NotAvailableYet what="Traffic" icon={GraphIcon} />;
  const data = state.status === 'ok' ? state.data : undefined;
  return (
    <Traffic
      {...data}
      referringSites={data?.referringSites ?? []}
      popularContent={data?.popularContent ?? []}
      isLoading={state.status === 'loading'}
      error={state.status === 'error' ? (state.error instanceof Error ? state.error.message : String(state.error)) : undefined}
    />
  );
}
