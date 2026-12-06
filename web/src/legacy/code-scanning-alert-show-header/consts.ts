// Ported from /work/frontend/packages/code-scanning-alert-show-header/consts.ts.
// Changed: values are the REST `dismissed_reason` strings; `Mitigated` is dropped (not a REST reason).
import type { DismissalReason } from '../platform-patterns/DismissAlertModal/DismissAlertModal';

export const COMMENT_MAX_LENGTH = 280;

export const DISMISSAL_REASONS: DismissalReason[] = [
  { value: 'false positive', label: 'False positive', caption: 'This alert is not valid' },
  { value: 'used in tests', label: 'Used in tests', caption: 'This alert is not in production code' },
  { value: "won't fix", label: "Won't fix", caption: 'This alert is not relevant' },
];

export const DISMISS_COPY = {
  title: 'Dismiss alert',
  reasonLabel: 'Select a reason to dismiss this alert.',
  submitLabel: 'Dismiss',
};
