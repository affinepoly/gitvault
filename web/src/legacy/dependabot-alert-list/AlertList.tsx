// Ported from /work/frontend/packages/dependabot-alert-list/components/AlertList.tsx.
// Changed: no bulk actions header (no bulk endpoint); the Results landmark is a plain <section>.
import type { ComponentProps } from 'react';

import { AlertFilters } from './AlertFilters';
import { AlertListHeader } from './AlertListHeader';
import { AlertRow } from './AlertRow';
import { EmptyState } from './EmptyState';
import { NoResults } from './NoResults';
import type { DependabotAlert } from './types';

export type AlertListProps = ComponentProps<typeof AlertFilters> & {
  alerts: DependabotAlert[];
  filtersApplied: boolean;
};

export const AlertList = ({ alerts, filtersApplied, ...filterProps }: AlertListProps) => {
  const { currentState, repository, queryString } = filterProps;
  const hasAlerts = alerts.length > 0;

  return (
    <div className="border rounded-2">
      <AlertListHeader>
        <AlertFilters {...filterProps} />
      </AlertListHeader>
      <section aria-label={`${currentState} alerts`}>
        {hasAlerts ? (
          <ul aria-label={`${currentState} alerts`} className="list-style-none">
            {alerts.map((alert) => (
              <AlertRow key={alert.number} {...alert} repository={repository} queryString={queryString} />
            ))}
          </ul>
        ) : filtersApplied ? (
          <NoResults state={currentState} repository={repository} />
        ) : (
          <EmptyState state={currentState} />
        )}
      </section>
    </div>
  );
};
