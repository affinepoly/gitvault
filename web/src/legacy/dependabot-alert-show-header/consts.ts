// Ported from /work/frontend/packages/dependabot-alert-show-header/consts.ts.
// Changed: reason values are the REST `dismissed_reason` values (legacy posted the Rails form values).
import type { DismissalReason } from '../platform-patterns/DismissAlertModal/DismissAlertModal';

export const DIRECT_DISMISSAL_COMMENT_MAX_LENGTH = 280;

// Mirrors `RepositoryVulnerabilityAlert::DISMISS_REASONS` in gitvault/gitvault.
export const DISMISSAL_REASONS: DismissalReason[] = [
  { value: 'fix_started', label: 'A fix has already been started' },
  { value: 'no_bandwidth', label: 'No bandwidth to fix this' },
  { value: 'tolerable_risk', label: 'Risk is tolerable to this project' },
  { value: 'inaccurate', label: 'This alert is inaccurate or incorrect' },
  { value: 'not_used', label: 'Vulnerable code is not actually used' },
];

export const DISMISS_COPY = {
  title: 'Dismiss alert',
  reasonLabel: 'Select a reason to dismiss this alert.',
  submitLabel: 'Dismiss',
};
