/**
 * Secret scanning alert (`/{owner}/{repo}/security/secret-scanning/{n}`), the
 * legacy secret-scanning-alerts Show page: ShowHeader (secret type title,
 * "GitVault detected a secret", Close as / Reopen), the closed / bypassed notice,
 * ShowLocations, and the metadata sidebar (Secret type, Validity, Tags).
 *
 * The secret value is never shown: the alert and PATCH requests send
 * `hide_secret=true` and the location boxes do not render code snippets.
 * Data: `GET .../secret-scanning/alerts/{n}`, `/locations`, `PATCH` (mocked until mounted).
 */
import { KeyIcon, ShieldCheckIcon, ShieldSlashIcon } from '@primer/octicons-react';
import { Banner, Link } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { useState } from 'react';
import { Link as RouterLink, useParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { getSecretScanningAlert, listSecretLocations, updateSecretScanningAlert, type SecretScanningAlert, type SecretScanningUpdate } from '../../api/security';
import { useAsync } from '../../components/common';
import { resolutionText } from '../../legacy/secret-scanning-alerts/helper';
import { ShowHeader } from '../../legacy/secret-scanning-alerts/ShowHeader';
import { ShowLocations } from '../../legacy/secret-scanning-alerts/ShowLocations';
import { TokenTagsPane, TokenTypePane, ValidityPane } from '../../legacy/secret-scanning-alerts/TokenMetadata';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync } from '../repo-tabs/Unavailable';
import { secretRow } from './mappers';
import { blobPath, commitPath, secretScanningListPath } from './paths';
import { ShowContainer, ShowPage } from './SecurityLayout';
import { useStickyAsync } from './useStickyAsync';

function ClosedNotice({ alert }: { alert: SecretScanningAlert }) {
  if (alert.state !== 'resolved' || !alert.resolution) return null;
  const Icon = alert.resolution === 'revoked' ? ShieldCheckIcon : ShieldSlashIcon;
  return (
    <div style={{ gap: 'var(--base-size-8)' }} className="d-flex flex-items-start p-3 mb-4 border rounded-2 bgColor-muted">
      <Icon className="fgColor-muted mt-1" />
      <div>
        <span className="text-bold">{alert.resolved_by?.login ?? 'Someone'}</span> closed this as <span className="text-bold">{resolutionText(alert.resolution)}</span>{' '}
        {alert.resolved_at && <RelativeTime datetime={alert.resolved_at} />}
        {alert.resolution_comment && <div className="mt-1 fgColor-muted">{alert.resolution_comment}</div>}
      </div>
    </div>
  );
}

function AlertPage({ alert, onUpdate }: { alert: SecretScanningAlert; onUpdate: (b: SecretScanningUpdate) => Promise<void> }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const row = secretRow(alert);
  const locations = useAsync(() => listSecretLocations(api, loc.owner, loc.repo, alert.number), [api, loc.owner, loc.repo, alert.number]);
  return (
    <ShowPage
      header={
        <ShowHeader
          alert={row}
          backButtonUrl={secretScanningListPath(loc)}
          onClose={(resolution, comment) => onUpdate({ state: 'resolved', resolution: resolution as SecretScanningUpdate['resolution'], resolution_comment: comment || undefined })}
          onReopen={() => onUpdate({ state: 'open' })}
        />
      }
      main={
        <>
          <ClosedNotice alert={alert} />
          {alert.push_protection_bypassed && (
            <Banner
              className="mb-4"
              variant="warning"
              title="Push protection bypassed"
              description={
                <>
                  <span className="text-bold">{alert.push_protection_bypassed_by?.login ?? 'Someone'}</span> bypassed push protection for this secret{' '}
                  {alert.push_protection_bypassed_at && <RelativeTime datetime={alert.push_protection_bypassed_at} />}.
                </>
              }
            />
          )}
          {alert.publicly_leaked && (
            <Banner className="mb-4" variant="critical" title="Public leak" description="This secret was also found in a public location. Revoke it and rotate it with the provider." />
          )}
          <TabAsync state={locations} what="Secret locations" icon={KeyIcon} label="Loading locations…">
            {(locs) => <ShowLocations locations={locs.filter((l) => l.type === 'commit')} blobPath={(sha, path) => blobPath(loc, sha, path)} commitPath={(sha) => commitPath(loc, sha)} />}
          </TabAsync>
        </>
      }
      sidebar={
        <>
          <h2 className="sr-only">Alert metadata</h2>
          <TokenTypePane alert={row} />
          <ValidityPane alert={row} />
          <TokenTagsPane alert={row} />
        </>
      }
    />
  );
}

export function SecretScanningAlertView() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const n = Number(useParams().number);
  const [version, setVersion] = useState(0);
  const state = useStickyAsync(() => getSecretScanningAlert(api, loc.owner, loc.repo, n), `${loc.owner}/${loc.repo}#${n}`, [api, version]);
  const onUpdate = async (body: SecretScanningUpdate) => {
    await updateSecretScanningAlert(api, loc.owner, loc.repo, n, body);
    setVersion((v) => v + 1);
  };
  if (state.status !== 'ok')
    return (
      <ShowContainer>
        <p className="mb-3">
          <Link as={RouterLink} to={secretScanningListPath(loc)}>
            ← Secret scanning alerts
          </Link>
        </p>
        <TabAsync state={state} what="This secret scanning alert" icon={KeyIcon} label="Loading alert…">
          {() => null}
        </TabAsync>
      </ShowContainer>
    );
  return <AlertPage alert={state.data} onUpdate={onUpdate} />;
}
