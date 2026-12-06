// Ported from /work/frontend/packages/dependabot-alert-list/components/AlertListHeader.tsx (unchanged).
import { clsx } from 'clsx';
import type { PropsWithChildren } from 'react';
import { Stack } from '@primer/react';

import styles from './AlertListHeader.module.css';

export const AlertListHeader = ({ children }: PropsWithChildren) => (
  <Stack direction="horizontal" padding="condensed" className={clsx(styles.AlertListHeader, 'color-bg-subtle')}>
    {children}
  </Stack>
);
