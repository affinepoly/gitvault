// Ported from /work/frontend/packages/code-scanning-alert-sidebar/components/SeveritySection.tsx.
// Changed: the filter link goes through react-router.
import { Label, Tooltip } from '@primer/react';
import type { LabelColorOptions } from '@primer/react';
import { useMemo } from 'react';
import { Link } from 'react-router-dom';

import { AlertMetadata } from '../platform-patterns/AlertPageSidebar/AlertMetadata';
import { RuleSeverity, SecuritySeverity } from '../code-scanning-shared/types';

export type SeveritySectionProps = {
  ruleSeverity: RuleSeverity;
  securitySeverity: SecuritySeverity | null;
  severityFilterUrl: string;
};

type SeverityLabel = {
  variant: LabelColorOptions;
  label: string;
};

export function SeveritySection({ ruleSeverity, securitySeverity, severityFilterUrl }: SeveritySectionProps) {
  const severityLabel = useMemo((): SeverityLabel | undefined => {
    switch (securitySeverity) {
      case SecuritySeverity.Low:
        return { variant: 'secondary', label: 'Low' };
      case SecuritySeverity.Medium:
        return { variant: 'attention', label: 'Medium' };
      case SecuritySeverity.High:
        return { variant: 'severe', label: 'High' };
      case SecuritySeverity.Critical:
        return { variant: 'danger', label: 'Critical' };
    }
    switch (ruleSeverity) {
      case RuleSeverity.Note:
        return { variant: 'secondary', label: 'Note' };
      case RuleSeverity.Warning:
        return { variant: 'secondary', label: 'Warning' };
      case RuleSeverity.Error:
        return { variant: 'secondary', label: 'Error' };
    }

    return undefined;
  }, [securitySeverity, ruleSeverity]);

  if (!severityLabel) {
    return null;
  }

  return (
    <AlertMetadata title="Severity">
      <Tooltip text={`Filter alerts by '${severityLabel.label.toLowerCase()}' severity.`}>
        <Label as={Link} to={severityFilterUrl} variant={severityLabel.variant} size="large">
          {severityLabel.label}
        </Label>
      </Tooltip>
    </AlertMetadata>
  );
}
