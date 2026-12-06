// Ported from /work/frontend/packages/code-scanning-alert-sidebar/components/CodeScanningAlertSidebar.tsx and
// AffectedBranches.tsx / AffectedBranchItem.tsx. Changed: assignees, tracking, development (create branch,
// linked PRs), security campaigns, runtime risks and the delete-configuration dialog are dropped (no REST
// endpoints, or Copilot autofix which is out of scope). Affected branches come from the alert instances.
import { CheckCircleFillIcon, GitBranchIcon, XCircleFillIcon } from '@primer/octicons-react';
import { ActionList, Label, LabelGroup } from '@primer/react';
import { Link } from 'react-router-dom';

import { AlertMetadata } from '../platform-patterns/AlertPageSidebar/AlertMetadata';
import { CweItem } from '../platform-patterns/AlertPageSidebar/CweItem';
import type { RuleSeverity, SecuritySeverity } from '../code-scanning-shared/types';
import { SeveritySection } from './SeveritySection';

export type AffectedBranch = { name: string; fixed: boolean; path: string };

export type CodeScanningAlertSidebarProps = {
  ruleSeverity: RuleSeverity;
  securitySeverity: SecuritySeverity | null;
  severityFilterUrl: string;
  affectedBranches: AffectedBranch[] | null;
  ruleTags: { name: string; path: string }[];
  cweNumbers: number[];
};

export function CodeScanningAlertSidebar({ ruleSeverity, securitySeverity, severityFilterUrl, affectedBranches, ruleTags, cweNumbers }: CodeScanningAlertSidebarProps) {
  return (
    <>
      <h2 className="sr-only">Alert metadata</h2>

      <SeveritySection ruleSeverity={ruleSeverity} securitySeverity={securitySeverity} severityFilterUrl={severityFilterUrl} />

      <AlertMetadata title="Affected branches">
        {affectedBranches === null ? (
          <span>Loading branches…</span>
        ) : affectedBranches.length === 0 ? (
          <span>None</span>
        ) : (
          <ActionList variant="full">
            {affectedBranches.map((b) => (
              <ActionList.LinkItem key={b.name} as={Link} to={b.path}>
                <ActionList.LeadingVisual>
                  <GitBranchIcon />
                </ActionList.LeadingVisual>
                <span className="text-mono">{b.name}</span>
                <ActionList.TrailingVisual>
                  {b.fixed ? <CheckCircleFillIcon aria-label="Fixed" className="fgColor-done" /> : <XCircleFillIcon aria-label="Affected" className="fgColor-danger" />}
                </ActionList.TrailingVisual>
              </ActionList.LinkItem>
            ))}
          </ActionList>
        )}
      </AlertMetadata>

      {ruleTags.length > 0 && (
        <AlertMetadata title="Tags">
          <LabelGroup>
            {ruleTags.map((tag) => (
              <Label variant="secondary" key={tag.name} as={Link} to={tag.path}>
                {tag.name}
              </Label>
            ))}
          </LabelGroup>
        </AlertMetadata>
      )}

      {cweNumbers.length > 0 && (
        <AlertMetadata title="Weaknesses">
          {cweNumbers.map((cwe) => (
            <CweItem key={cwe} number={cwe} />
          ))}
        </AlertMetadata>
      )}
    </>
  );
}
