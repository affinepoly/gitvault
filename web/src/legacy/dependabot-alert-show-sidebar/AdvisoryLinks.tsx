// Ported from /work/frontend/packages/dependabot-alert-show-sidebar/components/AdvisoryLinks.tsx.
// Changed: links go to the advisory references from the API (the global Advisory Database pages are not
// part of this app); the analytics attribute is dropped.
import { LinkExternalIcon, ShieldLockIcon } from '@primer/octicons-react';
import { ActionList } from '@primer/react';

import { AlertMetadata } from '../platform-patterns/AlertPageSidebar/AlertMetadata';

/** Renders links to the advisory and its references. */
export const AdvisoryLinks = ({ ghsaId, references }: { ghsaId: string; references: string[] }) => (
  <AlertMetadata>
    <ActionList variant="full">
      <ActionList.LinkItem href={`https://gitvault.com/advisories/${encodeURIComponent(ghsaId)}`} target="_blank" rel="noopener noreferrer" data-test-selector="advisory-link">
        <ActionList.LeadingVisual>
          <ShieldLockIcon />
        </ActionList.LeadingVisual>
        See advisory in GitVault Advisory Database
      </ActionList.LinkItem>
      {references
        .filter((u) => /^https?:\/\//.test(u) && !u.includes(`/advisories/${ghsaId}`))
        .slice(0, 3)
        .map((u) => (
          <ActionList.LinkItem key={u} href={u} target="_blank" rel="noopener noreferrer">
            <ActionList.LeadingVisual>
              <LinkExternalIcon />
            </ActionList.LeadingVisual>
            {u.replace(/^https?:\/\//, '')}
          </ActionList.LinkItem>
        ))}
    </ActionList>
  </AlertMetadata>
);
