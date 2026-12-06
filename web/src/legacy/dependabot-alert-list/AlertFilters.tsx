// Ported from /work/frontend/packages/dependabot-alert-list/components/AlertFilters.tsx.
// Changed: filter options are passed in (facets of the loaded alerts); navigation through react-router.
import { useCallback } from 'react';
import { ShieldCheckIcon, ShieldIcon } from '@primer/octicons-react';
import { Stack } from '@primer/react';
import { useNavigate } from 'react-router-dom';

import { replaceQualifier } from '../../api/security';
import { AlertFilterMenu } from './AlertFilterMenu';
import { AlertSortMenu } from './AlertSortMenu';
import { AlertStateFilter } from './AlertStateFilter';
import { dependabotAlertListPath } from './paths';
import type { DependabotAlertFilter, DependabotAlertListRepository, DependabotAlertSort, DependabotAlertState, FilterOption } from './types';

type AlertFiltersProps = {
  repository: DependabotAlertListRepository;
  openCount: number;
  closedCount: number;
  currentState: DependabotAlertState;
  queryString: string;
  currentSort: DependabotAlertSort | null;
  filterOptions: Record<DependabotAlertFilter, FilterOption[]>;
  selected: Partial<Record<string, string[]>>;
};

export const AlertFilters = (props: AlertFiltersProps) => {
  const { repository, openCount, closedCount, queryString, currentState, currentSort, filterOptions, selected } = props;

  const navigate = useNavigate();

  const isOpen = currentState === 'open';
  const isClosed = currentState === 'closed';

  const onFilterSelectionChange = useCallback(
    (_filter: DependabotAlertFilter, qualifier: string, ids: string[]) =>
      navigate(dependabotAlertListPath({ repository, queryString: replaceQualifier(queryString, qualifier, ids.length ? ids : undefined) })),
    [navigate, queryString, repository],
  );

  const menu = (filter: DependabotAlertFilter, qualifier: string, label: string) => (
    <AlertFilterMenu key={filter} filter={filter} label={label} options={filterOptions[filter]} selectedOptionIds={selected[qualifier] ?? []} onSelectedChange={onFilterSelectionChange} />
  );

  return (
    <Stack direction="horizontal" gap="tight" wrap="wrap" justify="space-between" className="flex-1">
      <Stack direction="horizontal" wrap="wrap" aria-label="Filter alerts by state" role="group">
        <AlertStateFilter to={dependabotAlertListPath({ repository, state: 'open' })} icon={ShieldIcon} label="Open" count={openCount} isCurrent={isOpen} />
        <AlertStateFilter to={dependabotAlertListPath({ repository, state: 'closed' })} icon={ShieldCheckIcon} label="Closed" count={closedCount} isCurrent={isClosed} />
      </Stack>

      <Stack direction="horizontal" wrap="wrap" aria-label="Filter and sort alerts" role="group">
        {isClosed && menu('closedAs', 'resolution', 'Closed as')}
        {menu('package', 'package', 'Package')}
        {menu('ecosystem', 'ecosystem', 'Ecosystem')}
        {menu('manifest', 'manifest', 'Manifest')}
        {menu('severity', 'severity', 'Severity')}

        <AlertSortMenu repository={repository} queryString={queryString} currentSort={currentSort} />
      </Stack>
    </Stack>
  );
};
