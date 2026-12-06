// Ported from /work/frontend/packages/dependabot-alert-show-sidebar/components/SeverityLabel.tsx.
// Changed: also accepts the REST `medium` spelling.
import { Label } from '@primer/react';
import type { LabelColorOptions } from '@primer/react';

export type DependabotAlertSeverity = 'critical' | 'high' | 'moderate' | 'medium' | 'low';

// Rails' `SeverityLabelComponent` schemes have no Primer React equivalent, so they are remapped here.
const VARIANTS: Record<DependabotAlertSeverity, LabelColorOptions> = {
  critical: 'danger',
  high: 'severe',
  moderate: 'attention',
  medium: 'attention',
  low: 'secondary',
};

export const SeverityLabel = ({ severity }: { severity: DependabotAlertSeverity | null }) => (
  <Label size="large" variant={severity ? VARIANTS[severity] : 'secondary'} className="text-capitalize">
    {severity ?? 'unknown'}
  </Label>
);
