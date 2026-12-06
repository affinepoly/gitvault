/**
 * Secret scanning alerts (`#/{owner}/{repo}/security/secret-scanning?q=&page=`),
 * the legacy secret-scanning-alerts Index page (IndexHeading, filter bar, IndexTable)
 * with the table ported in src/legacy/secret-scanning-alerts/IndexTable.tsx.
 *
 * Data: `GET /repos/{o}/{r}/secret-scanning/alerts?hide_secret=true` (qualifiers
 * mapped by `secretScanningParams`). Secret values are never requested; the
 * token preview reads "No preview" unless the server itself returns a value.
 */
import { KeyIcon } from '@primer/octicons-react';
import { Heading } from '@primer/react';
import { useMemo } from 'react';
import { useSearchParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { facetCounts, listSecretScanningAlerts, parseAlertQuery, replaceQualifier } from '../../api/security';
import { useAsync } from '../../components/common';
import { resolutionText } from '../../legacy/secret-scanning-alerts/helper';
import { IndexTable, type IndexTableMenus } from '../../legacy/secret-scanning-alerts/IndexTable';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync } from '../repo-tabs/Unavailable';
import { AlertFilterBar, AlertPagination, lastPage } from './ListChrome';
import { qualifierOptions, secretRow } from './mappers';
import { secretScanningAlertPath, secretScanningListPath } from './paths';

export const DEFAULT_SECRET_QUERY = 'is:open';


export function SecretScanningListView() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [params] = useSearchParams();
  const queryString = params.get('q') ?? DEFAULT_SECRET_QUERY;
  const page = Math.max(1, Number(params.get('page') ?? 1) || 1);
  const q = useMemo(() => parseAlertQuery(queryString), [queryString]);
  const state = useAsync(() => listSecretScanningAlerts(api, loc.owner, loc.repo, queryString, page), [api, loc.owner, loc.repo, queryString, page]);
  const listPath = (query: string) => secretScanningListPath(loc, query || DEFAULT_SECRET_QUERY);

  return (
    <>
      <Heading as="h2" variant="medium" className="mb-3">
        Secret scanning alerts
      </Heading>
      <AlertFilterBar query={queryString} label="Filter alerts" placeholder="Search or filter alerts" toPath={listPath} />
      <TabAsync state={state} what="Secret scanning" icon={KeyIcon} label="Loading alerts…">
        {(data) => {
          const text = q.text.toLowerCase();
          const rows = data.items.map(secretRow).filter((a) => !text || a.label.toLowerCase().includes(text) || a.slug.includes(text));
          const menus: IndexTableMenus = {
            closedAs: qualifierOptions(
              queryString,
              'resolution',
              ['false_positive', 'wont_fix', 'revoked', 'used_in_tests'].map((v) => ({ value: v, label: resolutionText(v) })),
              q.filters.resolution?.[0],
            ),
            validity: qualifierOptions(
              queryString,
              'validity',
              [
                { value: 'active', label: 'Active' },
                { value: 'inactive', label: 'Inactive' },
                { value: 'unknown', label: 'Unknown' },
              ],
              q.filters.validity?.[0],
            ),
            secretType: qualifierOptions(
              queryString,
              'secret_type',
              facetCounts(data.items, (a) => a.secret_type).map((f) => ({ value: f.value, label: data.items.find((a) => a.secret_type === f.value)?.secret_type_display_name || f.value })),
              q.filters['secret_type']?.[0],
            ),
            sort: [
              { label: 'Newest', checked: !q.sort || q.sort === 'created-desc', query: replaceQualifier(queryString, 'sort', undefined) },
              { label: 'Oldest', checked: q.sort === 'created-asc', query: replaceQualifier(queryString, 'sort', 'created-asc') },
              { label: 'Recently updated', checked: q.sort === 'updated-desc', query: replaceQualifier(queryString, 'sort', 'updated-desc') },
              { label: 'Least recently updated', checked: q.sort === 'updated-asc', query: replaceQualifier(queryString, 'sort', 'updated-asc') },
            ],
          };
          return (
            <>
              <IndexTable
                alerts={rows}
                openCount={data.open}
                closedCount={data.closed}
                isOpen={q.state === 'open'}
                openQuery={replaceQualifier(replaceQualifier(queryString, 'is', 'open'), 'resolution', undefined)}
                closedQuery={replaceQualifier(queryString, 'is', 'closed')}
                defaultQuery={DEFAULT_SECRET_QUERY}
                isDefaultQuery={queryString.trim() === DEFAULT_SECRET_QUERY}
                menus={menus}
                alertPath={(n) => secretScanningAlertPath(loc, n)}
                listPath={listPath}
              />
              <AlertPagination page={page} last={lastPage(data.links, page)} toPath={(p) => `${listPath(queryString)}&page=${p}`} />
            </>
          );
        }}
      </TabAsync>
    </>
  );
}
