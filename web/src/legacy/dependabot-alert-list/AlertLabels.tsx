// Ported from /work/frontend/packages/dependabot-alert-list/components/AlertLabels.tsx.
// Changed: filter links go through react-router; `replaceQualifier` comes from src/api/security.ts.
import { Label, LabelGroup, VisuallyHidden } from '@primer/react';
import type { LabelProps } from '@primer/react';
import { Link } from 'react-router-dom';

import { replaceQualifier } from '../../api/security';
import { dependabotAlertListPath } from './paths';
import type { DependabotAlert, DependabotAlertListRepository, DependabotAlertReachability, DependabotAlertSeverity } from './types';

import styles from './AlertLabels.module.css';

const SEVERITY: Record<DependabotAlertSeverity, { text: string; variant: LabelProps['variant'] }> = {
  critical: { text: 'Critical risk', variant: 'danger' },
  high: { text: 'High risk', variant: 'severe' },
  moderate: { text: 'Moderate risk', variant: 'attention' },
  low: { text: 'Low risk', variant: 'secondary' },
};

const REACHABILITY: Record<DependabotAlertReachability, string> = {
  reachable: 'Reachable',
  potentially_reachable: 'Potentially reachable',
  unreachable: 'Not reachable',
  unavailable: 'Unavailable',
};

type AlertLabelsProps = Pick<DependabotAlert, 'severity' | 'reachability' | 'dependencyScope' | 'dependencyRelationship'> & {
  repository: DependabotAlertListRepository;
  queryString: string;
};

export const AlertLabels = (props: AlertLabelsProps) => {
  const { severity, reachability, repository, queryString, dependencyScope, dependencyRelationship } = props;

  const getFilterPath = (qualifier: string, value: string) => dependabotAlertListPath({ repository, queryString: replaceQualifier(queryString, qualifier, value) });

  const labels = [];

  if (severity) {
    const { text, variant } = SEVERITY[severity];
    labels.push(
      <Label
        key="severity"
        as={Link}
        to={getFilterPath('severity', severity)}
        variant={variant}
        data-severity={severity}
        className={styles.AlertRowSeverity}
        aria-label={`Filter alerts by ${text} severity`}
      >
        {text}
      </Label>,
    );
  }

  if (reachability)
    labels.push(
      <Label key="reachability">
        <VisuallyHidden>Reachability: </VisuallyHidden>
        {REACHABILITY[reachability]}
      </Label>,
    );

  if (dependencyScope === 'development')
    labels.push(
      <Label key="scope" as={Link} to={getFilterPath('scope', 'development')} aria-label="Filter alerts by Development scope">
        Development
      </Label>,
    );

  if (dependencyRelationship === 'direct')
    labels.push(
      <Label key="relationship" as={Link} to={getFilterPath('relationship', 'direct')} aria-label="Filter alerts by Direct relationship">
        Direct
      </Label>,
    );

  return <LabelGroup className={styles.AlertLabels}>{labels}</LabelGroup>;
};
