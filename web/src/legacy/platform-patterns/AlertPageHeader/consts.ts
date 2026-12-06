// Copied from /work/frontend/packages/platform-patterns/src/components/AlertPageHeader/consts.ts (unchanged).
import type { AlertStatus } from './types';

/**
 * Default alert status labels
 */
export const AlertStatusLabels: Record<AlertStatus, string> = {
  open: 'Open',
  fixed: 'Fixed',
  dismissed: 'Dismissed',
  closed: 'Closed',
};

/**
 * Mapping from AlertStatus to StateLabel status values
 */
export const StateLabelStatusMap: Record<AlertStatus, 'alertOpened' | 'alertFixed' | 'alertDismissed' | 'alertClosed'> = {
  open: 'alertOpened',
  fixed: 'alertFixed',
  dismissed: 'alertDismissed',
  closed: 'alertClosed',
};
