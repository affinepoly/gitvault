// Ported from /work/frontend/packages/code-scanning-shared/components/RuleSeverityBadge.tsx (unchanged apart
// from an optional `className`, used by the list rows for `flex-shrink-0`).
import { AlertIcon, CircleSlashIcon, NoteIcon, XIcon } from '@primer/octicons-react';
import { Label } from '@primer/react';

import { RuleSeverity } from './types';

export type RuleSeverityBadgeProps = {
  severity: RuleSeverity;
  className?: string;
};

export function RuleSeverityBadge({ severity, className }: RuleSeverityBadgeProps) {
  const label = (Icon: typeof NoteIcon, color: string, text: string) => (
    <Label variant="secondary" className={className}>
      <Icon className={`${color} pr-1`} />
      {text}
    </Label>
  );
  switch (severity) {
    case RuleSeverity.Note:
      return label(NoteIcon, 'color-fg-default', 'Note');
    case RuleSeverity.Warning:
      return label(AlertIcon, 'color-fg-attention', 'Warning');
    case RuleSeverity.Error:
      return label(CircleSlashIcon, 'color-fg-danger', 'Error');
    case RuleSeverity.Nit:
      return label(NoteIcon, 'color-fg-default', 'Nit');
    case RuleSeverity.Low:
      return label(NoteIcon, 'color-fg-default', 'Low');
    case RuleSeverity.Medium:
      return label(AlertIcon, 'color-fg-attention', 'Medium');
    case RuleSeverity.High:
      return label(CircleSlashIcon, 'color-fg-danger', 'High');
    case RuleSeverity.Critical:
      return label(CircleSlashIcon, 'color-fg-danger', 'Critical');
    case RuleSeverity.Failure:
      return label(XIcon, 'color-fg-danger', 'Check failure');
    case RuleSeverity.Notice:
      return label(NoteIcon, 'color-fg-default', 'Notice');
    default:
      return null;
  }
}
