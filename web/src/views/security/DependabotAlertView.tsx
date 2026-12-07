/**
 * Dependabot alert (`/{owner}/{repo}/security/dependabot/{n}`), after the
 * server-rendered /work/decoded/app/components/dependabot_alerts/show_component.html.erb
 * inside Repos::Security::SecurityShowPageComponent: the ported
 * dependabot-alert-show-header (title, state, package and manifest, dismiss /
 * reopen), the package / affected versions / patched version Box with the
 * advisory description, the activity timeline, and the ported
 * dependabot-alert-show-sidebar.
 *
 * Data: `GET /repos/{o}/{r}/dependabot/alerts/{n}`; dismiss and reopen use
 * `PATCH` on the same path (gitvault-api-security, mocked until mounted).
 */
import { useCopyToClipboard } from '../../components/copy';
import { CheckIcon, CopyIcon, DependabotIcon, PackageIcon, ShieldCheckIcon, ShieldIcon, ShieldSlashIcon } from '@primer/octicons-react';
import { IconButton, Link, Timeline } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { useState } from 'react';
import { Link as RouterLink, useParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { getDependabotAlert, updateDependabotAlert, type DependabotAlert, type DependabotUpdate } from '../../api/security';
import { DependabotAlertShowHeader } from '../../legacy/dependabot-alert-show-header/DependabotAlertShowHeader';
import { DependabotAlertShowSidebar } from '../../legacy/dependabot-alert-show-sidebar/DependabotAlertShowSidebar';
import { useCurrentRepo } from '../../repos/RepoContext';
import { ShowContainer, ShowPage } from './SecurityLayout';
import { TabAsync } from '../repo-tabs/Unavailable';
import { dependabotSeverity } from './mappers';
import { blobPath, dependabotListPath } from './paths';
import { SecurityMarkdown } from './SecurityMarkdown';
import { useStickyAsync } from './useStickyAsync';
import styles from './Security.module.css';

function CopyButton({ value, label }: { value: string; label: string }) {
  const { copied, copy } = useCopyToClipboard(value);
  return (
    <IconButton
      icon={copied ? CheckIcon : CopyIcon}
      variant="invisible"
      size="small"
      aria-label={copied ? 'Copied!' : label}
      className="ml-2"
      onClick={() => void copy()}
    />
  );
}

/** DependabotAlerts::TimelineComponent: opened, then dismissed / fixed / auto-dismissed. */
export function DependabotTimeline({ alert }: { alert: DependabotAlert }) {
  const pkg = alert.dependency.package.name;
  return (
    <Timeline className="mt-4 ml-3">
      <Timeline.Item condensed>
        <Timeline.Badge>
          <ShieldIcon />
        </Timeline.Badge>
        <Timeline.Body>
          <span className="text-bold fgColor-default">Dependabot</span> opened this <RelativeTime datetime={alert.created_at} /> · detected in <span className="text-mono">{pkg}</span>
        </Timeline.Body>
      </Timeline.Item>
      {alert.state === 'dismissed' && alert.dismissed_at && (
        <Timeline.Item condensed>
          <Timeline.Badge>
            <ShieldSlashIcon />
          </Timeline.Badge>
          <Timeline.Body>
            <span className="text-bold fgColor-default">{alert.dismissed_by?.login ?? 'Someone'}</span> dismissed this as {alert.dismissed_reason?.replace(/_/g, ' ') ?? 'dismissed'} <RelativeTime datetime={alert.dismissed_at} />
            {alert.dismissed_comment ? <div className="mt-1 fgColor-default">{alert.dismissed_comment}</div> : null}
          </Timeline.Body>
        </Timeline.Item>
      )}
      {alert.state === 'fixed' && alert.fixed_at && (
        <Timeline.Item condensed>
          <Timeline.Badge className="fgColor-onEmphasis bgColor-done-emphasis">
            <ShieldCheckIcon />
          </Timeline.Badge>
          <Timeline.Body>
            <span className="text-bold fgColor-default">Dependabot</span> closed this as completed <RelativeTime datetime={alert.fixed_at} />
          </Timeline.Body>
        </Timeline.Item>
      )}
      {alert.state === 'auto_dismissed' && alert.auto_dismissed_at && (
        <Timeline.Item condensed>
          <Timeline.Badge>
            <ShieldSlashIcon />
          </Timeline.Badge>
          <Timeline.Body>
            <span className="text-bold fgColor-default">Dependabot</span> auto-dismissed this <RelativeTime datetime={alert.auto_dismissed_at} />
          </Timeline.Body>
        </Timeline.Item>
      )}
    </Timeline>
  );
}

function AlertPage({ alert, onUpdate }: { alert: DependabotAlert; onUpdate: (body: DependabotUpdate) => Promise<void> }) {
  const { loc, repo } = useCurrentRepo();
  const pkg = alert.dependency.package;
  const patched = alert.security_vulnerability.first_patched_version?.identifier ?? null;
  const advisory = alert.security_advisory;
  const dismissed = alert.state === 'dismissed';
  return (
    <ShowPage
      header={
        <DependabotAlertShowHeader
          alertTitle={advisory.summary}
          alertNumber={alert.number}
          alertOpenedAt={alert.created_at}
          backButtonPath={dependabotListPath(loc)}
          packageName={pkg.name}
          ecosystem={pkg.ecosystem}
          manifestPath={alert.dependency.manifest_path}
          manifestBlobPath={blobPath(loc, repo.default_branch, alert.dependency.manifest_path)}
          state={alert.state === 'auto_dismissed' ? 'dismissed' : alert.state}
          showDismissMetadata={dismissed}
          alertDismisser={alert.dismissed_by ? { url: `/${encodeURIComponent(alert.dismissed_by.login)}`, name: alert.dismissed_by.login, label: alert.dismissed_by.type === 'Bot' ? 'bot' : null } : null}
          alertDismissedAt={alert.dismissed_at}
          showAutoDismissMetadata={alert.state === 'auto_dismissed'}
          alertLastStateChangeAt={alert.auto_dismissed_at ?? alert.updated_at}
          showFixedMetadata={alert.state === 'fixed'}
          alertFixedAt={alert.fixed_at}
          onDismiss={(reason, comment) => onUpdate({ state: 'dismissed', dismissed_reason: reason as DependabotUpdate['dismissed_reason'], dismissed_comment: comment || undefined })}
          onReopen={() => onUpdate({ state: 'open' })}
        />
      }
      main={
        <>
          <div className={styles.Box}>
            <div className={`${styles.BoxHeader} px-5`}>
              <div className={`${styles.PackageGrid} text-small fgColor-muted mb-1`}>
                <div>Package</div>
                <div>Affected versions</div>
                <div>Patched version</div>
              </div>
              <div className={`${styles.PackageGrid} flex-items-start`}>
                <div className={styles.PackageCell}>
                  <PackageIcon className="fgColor-muted mr-1" />
                  <span className="text-bold">{pkg.name}</span>
                  <span className="fgColor-muted ml-1">({pkg.ecosystem})</span>
                </div>
                <div className="text-mono text-emphasized wb-break-word">{alert.security_vulnerability.vulnerable_version_range}</div>
                {patched ? (
                  <div className={styles.PackageCell}>
                    <span className="text-mono text-emphasized">{patched}</span>
                    <CopyButton value={patched} label="Copy the patched version" />
                  </div>
                ) : (
                  <div className="fgColor-muted">None</div>
                )}
              </div>
            </div>
            <div className={`${styles.BoxBody} px-5 pt-3 pb-5`}>
              <SecurityMarkdown source={advisory.description} />
            </div>
          </div>
          <DependabotTimeline alert={alert} />
        </>
      }
      sidebar={
        <DependabotAlertShowSidebar
          severity={dependabotSeverity(alert.security_vulnerability.severity ?? advisory.severity)}
          cvssScore={advisory.cvss?.score ?? null}
          cvssVector={advisory.cvss?.vector_string ?? null}
          cwes={(advisory.cwes ?? []).map((c) => ({ number: Number(c.cwe_id.replace(/\D/g, '')), name: c.name }))}
          cveId={advisory.cve_id}
          ghsaId={advisory.ghsa_id}
          assignees={(alert.assignees ?? []).map((u) => ({ login: u.login, avatarUrl: u.avatar_url }))}
          references={(advisory.references ?? []).map((r) => r.url)}
        />
      }
    />
  );
}

export function DependabotAlertView() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const n = Number(useParams().number);
  const [version, setVersion] = useState(0);
  const state = useStickyAsync(() => getDependabotAlert(api, loc.owner, loc.repo, n), `${loc.owner}/${loc.repo}#${n}`, [api, version]);
  const onUpdate = async (body: DependabotUpdate) => {
    await updateDependabotAlert(api, loc.owner, loc.repo, n, body);
    setVersion((v) => v + 1);
  };
  if (state.status !== 'ok')
    return (
      <ShowContainer>
        <p className="mb-3">
          <Link as={RouterLink} to={dependabotListPath(loc)}>
            ← Dependabot alerts
          </Link>
        </p>
        <TabAsync state={state} what="This Dependabot alert" icon={DependabotIcon} label="Loading alert…">
          {() => null}
        </TabAsync>
      </ShowContainer>
    );
  return <AlertPage alert={state.data} onUpdate={onUpdate} />;
}
