/**
 * Types for the AlertPageHeader pattern. The legacy `types.ts` of
 * /work/frontend/packages/platform-patterns/src/components/AlertPageHeader was not in the
 * dump; reconstructed from the props the components use.
 */
import type { ReactNode } from 'react';

export type AlertStatus = 'open' | 'fixed' | 'dismissed' | 'closed';

export interface AlertPageHeaderDetailsProps {
  subtitle?: ReactNode;
  status?: AlertStatus;
  timestamp?: Date;
  trailingMessage?: ReactNode;
}

export interface AlertPageHeaderProps extends AlertPageHeaderDetailsProps {
  title: ReactNode;
  alertNumber?: number;
  backButtonText?: string;
  backButtonUrl?: string;
  buttonGroup?: ReactNode;
}
