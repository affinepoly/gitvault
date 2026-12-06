// Ported from /work/frontend/packages/platform-patterns/src/components/AlertPageSidebar/AlertMetadataDetails.tsx (unchanged).
import { ChevronDownIcon, ChevronRightIcon } from '@primer/octicons-react';
import { Button, Details, Stack, useDetails } from '@primer/react';
import type { ReactNode } from 'react';

import styles from './AlertMetadataDetails.module.css';

export const AlertMetadataDetails = ({ summary, children }: { summary: ReactNode; children: ReactNode }) => {
  const { getDetailsProps } = useDetails({});
  const detailsProps = getDetailsProps();
  const leadingVisual = detailsProps.open ? ChevronDownIcon : ChevronRightIcon;

  return (
    <Details className={`rounded-2 ${styles.AlertMetadataDetails}`} data-component="AlertMetadataDetails" {...detailsProps}>
      <Button block as="summary" size="small" variant="invisible" alignContent="start" className="pl-1 py-3" leadingVisual={leadingVisual}>
        {summary}
      </Button>

      <Stack gap="condensed" className="pl-4 pr-2 pb-2">
        {children}
      </Stack>
    </Details>
  );
};
