// Ported from /work/frontend/packages/dependabot-alert-show-sidebar/DependabotAlertShowSidebar.tsx.
// Changed: malware, runtime risks, related alerts, EPSS and tags sections dropped (no REST data); assignees
// are read-only (the REST alert has no assign route); CVSS score shown under Severity as the Rails sidebar did.
import { Link } from '@primer/react';

import { UserAvatar } from '../../shell/UserAvatar';
import { AlertMetadata } from '../platform-patterns/AlertPageSidebar/AlertMetadata';
import { CweItem } from '../platform-patterns/AlertPageSidebar/CweItem';
import { AdvisoryLinks } from './AdvisoryLinks';
import { SeverityLabel, type DependabotAlertSeverity } from './SeverityLabel';

export type DependabotAlertShowSidebarProps = {
  severity: DependabotAlertSeverity | null;
  cvssScore: number | null;
  cvssVector: string | null;
  cwes: { number: number; name: string }[];
  cveId: string | null;
  ghsaId: string;
  assignees: { login: string; avatarUrl?: string }[];
  references: string[];
};

/** Renders the read-only metadata sidebar for a Dependabot alert show page. */
export const DependabotAlertShowSidebar = ({ severity, cvssScore, cvssVector, cwes, cveId, ghsaId, assignees, references }: DependabotAlertShowSidebarProps) => (
  <>
    <h2 className="sr-only">Alert metadata</h2>

    <AlertMetadata title="Severity" testId="alert-severity">
      <div style={{ gap: 'var(--base-size-8)' }} className="d-flex flex-items-center">
        <SeverityLabel severity={severity} />
        {cvssScore !== null && <span className="fgColor-default">{cvssScore.toFixed(1)} / 10</span>}
      </div>
      {cvssVector && <div className="mt-2 text-mono wb-break-all">{cvssVector}</div>}
    </AlertMetadata>

    <AlertMetadata title="Assignees" testId="assignees">
      {assignees.length ? (
        <ul className="list-style-none">
          {assignees.map((a) => (
            <li style={{ gap: 'var(--base-size-8)' }} key={a.login} className="d-flex flex-items-center py-1">
              <UserAvatar login={a.login} src={a.avatarUrl} size={20} />
              <Link href={`#/${encodeURIComponent(a.login)}`} muted className="text-bold">
                {a.login}
              </Link>
            </li>
          ))}
        </ul>
      ) : (
        'No one assigned'
      )}
    </AlertMetadata>

    {cwes.length > 0 && (
      <AlertMetadata title="Weaknesses" testId="cwe_section_component">
        {cwes.map((cwe) => (
          <CweItem key={cwe.number} number={cwe.number} name={cwe.name} />
        ))}
      </AlertMetadata>
    )}

    <AlertMetadata title="CVE ID">{cveId || 'No CVE'}</AlertMetadata>

    <AlertMetadata title="GHSA ID">{ghsaId}</AlertMetadata>

    <AdvisoryLinks ghsaId={ghsaId} references={references} />
  </>
);
