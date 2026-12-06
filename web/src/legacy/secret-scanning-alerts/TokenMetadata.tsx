// Ported from /work/frontend/packages/secret-scanning-alerts/components/show/metadata/{TokenTypePane,
// TokenMetadataSection,TokenTagsPane}.tsx. Changed: adds the provider and validity rows the REST alert has.
import { Label, LabelGroup } from '@primer/react';
import type { ReactNode } from 'react';

import { AlertMetadata } from '../platform-patterns/AlertPageSidebar/AlertMetadata';
import type { Alert } from './types';

export function TokenMetadataSection({ children, sectionName }: { children: ReactNode; sectionName?: string }) {
  return <AlertMetadata title={sectionName}>{children}</AlertMetadata>;
}

export function TokenTypePane({ alert }: { alert: Alert }) {
  return <TokenMetadataSection sectionName="Secret type">{alert.slug}</TokenMetadataSection>;
}

export function TokenTagsPane({ alert }: { alert: Alert }) {
  if (!alert.publicly_leaked && !alert.push_protection_bypassed) return null;
  return (
    <TokenMetadataSection sectionName="Tags">
      <LabelGroup>
        {alert.publicly_leaked && <Label variant="danger">Public leak</Label>}
        {alert.push_protection_bypassed && <Label variant="secondary">Push protection bypassed</Label>}
      </LabelGroup>
    </TokenMetadataSection>
  );
}

const VALIDITY: Record<Alert['validity'], { text: string; variant: 'danger' | 'secondary' | 'success' }> = {
  active: { text: 'Active', variant: 'danger' },
  inactive: { text: 'Inactive', variant: 'secondary' },
  unknown: { text: 'Possibly active', variant: 'secondary' },
};

export function ValidityPane({ alert }: { alert: Alert }) {
  const v = VALIDITY[alert.validity] ?? VALIDITY.unknown;
  return (
    <TokenMetadataSection sectionName="Validity">
      <Label variant={v.variant}>{v.text}</Label>
    </TokenMetadataSection>
  );
}
