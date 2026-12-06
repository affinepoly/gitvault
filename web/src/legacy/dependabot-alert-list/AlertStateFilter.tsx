// Ported from /work/frontend/packages/dependabot-alert-list/components/AlertStateFilter.tsx (unchanged apart from imports).
import { clsx } from 'clsx';
import type { Icon } from '@primer/octicons-react';
import { Button, CounterLabel } from '@primer/react';
import { Link } from 'react-router-dom';

import styles from './AlertStateFilter.module.css';

type AlertStateFilterProps = {
  to: string;
  icon: Icon;
  label: string;
  count: number;
  isCurrent: boolean;
};

export const AlertStateFilter = ({ to, icon: FilterIcon, label, count, isCurrent }: AlertStateFilterProps) => (
  <Button
    as={Link}
    to={to}
    variant="invisible"
    className={styles.AlertStateFilter}
    aria-current={isCurrent ? 'page' : undefined}
    leadingVisual={<FilterIcon className={clsx({ 'fgColor-default': isCurrent })} />}
    trailingVisual={<CounterLabel className={clsx({ 'fgColor-muted': !isCurrent })}>{countFormatter.format(count)}</CounterLabel>}
  >
    {label}
  </Button>
);

const countFormatter = new Intl.NumberFormat('en-US', { notation: 'compact', maximumFractionDigits: 1 });
