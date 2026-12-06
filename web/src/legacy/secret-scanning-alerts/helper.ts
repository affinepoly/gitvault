// Ported from /work/frontend/packages/secret-scanning-alerts/helper.ts (resolutionText) and
// components/shared/dismissal-consts.ts (DISMISSAL_REASONS). Unchanged apart from imports.
import type { DismissalReason } from '../platform-patterns/DismissAlertModal/DismissAlertModal';
import { ResolutionType } from './types';

export function resolutionText(resolutionType: ResolutionType | string) {
  switch (resolutionType) {
    case ResolutionType.FalsePositive:
      return 'false positive';
    case ResolutionType.WontFix:
      return "won't fix";
    case ResolutionType.Revoked:
      return 'revoked';
    case ResolutionType.UsedInTests:
      return 'used in tests';
    case ResolutionType.PatternDeleted:
      return 'pattern deleted';
    case ResolutionType.PatternEdited:
      return 'pattern edited';
    default:
      return String(resolutionType).replace(/_/g, ' ');
  }
}

export const COMMENT_MAX_LENGTH = 280;

// Close reasons for dismissing a single alert.
export const DISMISSAL_REASONS: DismissalReason[] = [
  { value: ResolutionType.Revoked, label: 'Revoked', caption: 'This secret has been revoked' },
  { value: ResolutionType.UsedInTests, label: 'Used in tests', caption: 'This secret is not in production code' },
  { value: ResolutionType.FalsePositive, label: 'False positive', caption: 'This alert is not valid' },
  { value: ResolutionType.WontFix, label: "Won't fix", caption: 'This alert is not relevant' },
];

/** Legacy `verificationStatusActive` (components/shared/VerificationStatus.tsx). */
export const verificationStatusActive = (validity: string) => validity === 'active';
