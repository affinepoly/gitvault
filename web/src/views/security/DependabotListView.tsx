/**
 * Dependabot alerts (`#/{owner}/{repo}/security/dependabot?q=&page=`), the legacy
 * dependabot-alert-list app (AlertListPage → AlertListHeading, FilterBar, AlertList,
 * AlertPagination), ported in src/legacy/dependabot-alert-list/.
 *
 * Data: `GET /repos/{o}/{r}/dependabot/alerts` with the search qualifiers mapped
 * to REST parameters (src/api/security.ts `dependabotParams`); open/closed totals
 * from `per_page=1` requests. "Most important", "Severity", "Manifest path" and
 * "Package name" order the loaded page client-side (REST sorts by date only), and
 * free text matches titles and package names on the page. Filter menu options
 * are facets of the loaded page.
 */
import { DependabotIcon, KebabHorizontalIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Heading, IconButton } from '@primer/react';
import { useMemo } from 'react';
import { useSearchParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { facetCounts, listDependabotAlerts, parseAlertQuery } from '../../api/security';
import { useAsync } from '../../components/common';
import { AlertList } from '../../legacy/dependabot-alert-list/AlertList';
import { getClosedAsLabel } from '../../legacy/dependabot-alert-list/closed-as-labels';
import type { DependabotAlert as Row, DependabotAlertFilter, DependabotAlertListRepository, DependabotAlertSort, FilterOption } from '../../legacy/dependabot-alert-list/types';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync } from '../repo-tabs/Unavailable';
import { AlertFilterBar, AlertPagination, lastPage } from './ListChrome';
import { dependabotRow, orderDependabotRows } from './mappers';
import { dependabotAlertPath, dependabotListPath, securityPath } from './paths';

export const DEFAULT_DEPENDABOT_QUERY = 'is:open';


const SEVERITIES = ['critical', 'high', 'moderate', 'low'];
const CLOSED_AS = ['fixed', 'auto-dismissed', 'fix-started', 'no-bandwidth', 'tolerable-risk', 'inaccurate', 'not-used'];

export function DependabotListView() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [params] = useSearchParams();
  const queryString = params.get('q') ?? DEFAULT_DEPENDABOT_QUERY;
  const page = Math.max(1, Number(params.get('page') ?? 1) || 1);
  const q = useMemo(() => parseAlertQuery(queryString), [queryString]);
  const state = useAsync(() => listDependabotAlerts(api, loc.owner, loc.repo, queryString, page), [api, loc.owner, loc.repo, queryString, page]);

  const repository: DependabotAlertListRepository = useMemo(() => ({ ownerLogin: loc.owner, name: loc.repo, listPath: securityPath(loc, 'dependabot') }), [loc]);

  return (
    <>
      <div className="d-flex flex-items-center mb-3">
        <Heading as="h2" variant="medium" className="flex-auto">
          Dependabot alerts
        </Heading>
        <ActionMenu>
          <ActionMenu.Anchor>
            <IconButton aria-label="More Dependabot options" icon={KebabHorizontalIcon} />
          </ActionMenu.Anchor>
          <ActionMenu.Overlay align="end">
            <ActionList>
              <ActionList.LinkItem href="#/notifications">Manage account notifications</ActionList.LinkItem>
            </ActionList>
          </ActionMenu.Overlay>
        </ActionMenu>
      </div>
      <div className="pt-2">
        <AlertFilterBar query={queryString} label="Filter alerts" placeholder="Search or filter alerts" toPath={(raw) => dependabotListPath(loc, raw || DEFAULT_DEPENDABOT_QUERY)} />
        <TabAsync state={state} what="Dependabot alerts" icon={DependabotIcon} label="Loading alerts…">
          {(data) => {
            const all = data.items.map((a) => dependabotRow(a, dependabotAlertPath(loc, a.number)));
            const text = q.text.toLowerCase();
            const rows = orderDependabotRows(text ? all.filter((r) => r.title.toLowerCase().includes(text) || r.packageName.toLowerCase().includes(text)) : all, q.sort);
            const facet = (fn: (r: Row) => string | null): FilterOption[] => facetCounts(all, fn).map(({ value, count }) => ({ id: value, label: value, count }));
            const filterOptions: Record<DependabotAlertFilter, FilterOption[]> = {
              package: facet((r) => r.packageName),
              ecosystem: facet((r) => r.ecosystem),
              manifest: facet((r) => r.manifestPath),
              severity: SEVERITIES.map((s) => ({ id: s, label: s[0]?.toUpperCase() + s.slice(1), count: all.filter((r) => r.severity === s).length })),
              closedAs: CLOSED_AS.map((s) => ({ id: s, label: getClosedAsLabel(s), count: all.filter((r) => r.closedReason === s).length })),
            };
            const filtersApplied = Object.keys(q.filters).length > 0 || q.text !== '';
            return (
              <>
                <AlertList
                  alerts={rows}
                  filtersApplied={filtersApplied}
                  repository={repository}
                  openCount={data.open}
                  closedCount={data.closed}
                  currentState={q.state}
                  queryString={queryString}
                  currentSort={(q.sort as DependabotAlertSort | null) ?? null}
                  filterOptions={filterOptions}
                  selected={q.filters}
                />
                <AlertPagination page={page} last={lastPage(data.links, page)} toPath={(p) => `${dependabotListPath(loc, queryString)}&page=${p}`} />
              </>
            );
          }}
        </TabAsync>
      </div>
    </>
  );
}
