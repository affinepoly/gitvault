// Ported from /work/frontend/packages/code-scanning-shared/components/SecuritySeverityBadge.tsx (unchanged apart
// from an optional `className`).
import { Label } from '@primer/react';

import { SecuritySeverity } from './types';

export function SecuritySeverityBadge({ severity, className }: { severity: SecuritySeverity; className?: string }) {
  switch (severity) {
    case SecuritySeverity.Low:
      return (
        <Label variant="primary" className={className}>
          Low
        </Label>
      );
    case SecuritySeverity.Medium:
      return (
        <Label variant="attention" className={className}>
          Medium
        </Label>
      );
    case SecuritySeverity.High:
      return (
        <Label variant="severe" className={className}>
          High
        </Label>
      );
    case SecuritySeverity.Critical:
      return (
        <Label variant="danger" className={className}>
          Critical
        </Label>
      );
    default:
      return null;
  }
}
