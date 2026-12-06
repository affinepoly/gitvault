// Ported from /work/frontend/packages/platform-patterns/src/components/AlertPageSidebar/AlertMetadata.tsx (unchanged
// apart from local imports; the props type was not in the dump and is reconstructed).
import { Text } from '@primer/react';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';

import { testIdProps } from '../../shims/test-id-props';
import styles from './AlertMetadata.module.css';
import { AlertMetadataContent } from './AlertMetadataContent';
import { AlertMetadataHeader, type AlertMetadataHeaderProps } from './AlertMetadataHeader';

export type AlertMetadataProps = Partial<Omit<AlertMetadataHeaderProps, 'testId'>> & { testId?: string; children?: ReactNode };

export const AlertMetadata = ({ testId, children, title, ...headerProps }: AlertMetadataProps) => (
  <Text as="div" size="small" className={clsx(styles.AlertMetadata, 'color-fg-muted')} {...(testId ? testIdProps(testId) : {})}>
    {title && <AlertMetadataHeader title={title} {...headerProps} />}
    <AlertMetadataContent>{children}</AlertMetadataContent>
  </Text>
);
