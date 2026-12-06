/**
 * Security overview (`#/{owner}/{repo}/security`), after the server-rendered
 * /work/decoded/app/views/repos/security/overview.html.erb: a responsive Box
 * with one row per feature (bold name, `•`, Enabled / Disabled / Needs setup
 * indicator, muted description, action link or small button on the right).
 *
 * Enablement is read from the API: SECURITY.md via the contents endpoint,
 * advisories / alerts by whether their list endpoint is served, private
 * vulnerability reporting and Dependabot alerts from their settings checks.
 * Nothing here shows an error: a feature whose endpoint is not served reads
 * "Disabled" or "Needs setup", as legacy did for repositories without it.
 */
import { Link, LinkButton, Text } from '@primer/react';
import type { ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { listAdvisories, openAlertCount, privateVulnerabilityReporting, securityPolicy, vulnerabilityAlertsEnabled } from '../../api/security';
import { Async, useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { indicatorsForDisplay, type Enablement } from './mappers';
import { Subhead } from './SecurityLayout';
import { advisoriesPath, codeScanningListPath, dependabotListPath, policyPath, secretScanningListPath } from './paths';
import styles from './Security.module.css';


function Row({ name, state, description, action }: { name: string; state: Enablement; description: ReactNode; action: ReactNode }) {
  const [text, color] = indicatorsForDisplay(state);
  return (
    <li className={`${styles.BoxRow} d-flex`}>
      <div className="d-flex flex-column flex-md-row flex-md-items-center flex-auto">
        <div className="flex-auto mr-2">
          <div>
            <span className="text-bold">{name} &#8226;</span>{' '}
            <Text as="span" weight="semibold" className={color === 'success' ? 'fgColor-success' : 'fgColor-muted'}>
              {text}
            </Text>{' '}
            <span className="fgColor-muted">{description}</span>
          </div>
        </div>
        <div className="d-flex flex-column flex-shrink-0 mt-2 mt-md-0">{action}</div>
      </div>
    </li>
  );
}

const RLink = ({ to, children }: { to: string; children: ReactNode }) => (
  <Link as={RouterLink} to={to} className="flex-shrink-0">
    {children}
  </Link>
);

export function OverviewView() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const { owner, repo } = loc;
  const state = useAsync(async () => {
    const [policy, advisories, pvr, depEnabled, dep, code, secret] = await Promise.all([
      securityPolicy(api, owner, repo),
      listAdvisories(api, owner, repo).then(
        () => true,
        () => false,
      ),
      privateVulnerabilityReporting(api, owner, repo),
      vulnerabilityAlertsEnabled(api, owner, repo),
      openAlertCount(api, owner, repo, 'dependabot'),
      openAlertCount(api, owner, repo, 'code-scanning'),
      openAlertCount(api, owner, repo, 'secret-scanning'),
    ]);
    return { policy: policy !== null, advisories, pvr, dependabot: depEnabled || dep !== null, codeScanning: code !== null, secretScanning: secret !== null };
  }, [api, owner, repo]);

  return (
    <>
      <Subhead>Security overview</Subhead>
      <Async state={state} label="Loading security overview…">
        {(s) => (
          <div className="my-md-3">
            <ul className={`${styles.Box} ${styles.BoxList}`}>
              <Row
                name="Security policy"
                state={s.policy ? 'enabled' : 'disabled'}
                description={s.policy ? 'View how to securely report security vulnerabilities for this repository' : 'Define how users should report security vulnerabilities for this repository'}
                action={
                  s.policy ? (
                    <RLink to={policyPath(loc)}>View security policy</RLink>
                  ) : (
                    <LinkButton as={RouterLink} to={policyPath(loc)} size="small">
                      Set up a security policy
                    </LinkButton>
                  )
                }
              />
              {s.advisories && (
                <Row
                  name="Security advisories"
                  state="enabled"
                  description="View or disclose security advisories for this repository"
                  action={<RLink to={advisoriesPath(loc)}>View security advisories</RLink>}
                />
              )}
              <Row
                name="Private vulnerability reporting"
                state={s.pvr ? 'enabled' : 'disabled'}
                description="Allow users to privately report potential security vulnerabilities"
                action={
                  s.pvr ? (
                    <RLink to={advisoriesPath(loc, 'triage')}>See reported vulnerabilities</RLink>
                  ) : (
                    <span className="text-small fgColor-muted text-italic">Administrators can enable this feature in this repository&apos;s settings</span>
                  )
                }
              />
              <Row
                name="Dependabot alerts"
                state={s.dependabot ? 'enabled' : 'disabled'}
                description="Get notified when one of your dependencies has a vulnerability"
                action={
                  s.dependabot ? (
                    <RLink to={dependabotListPath(loc)}>View Dependabot alerts</RLink>
                  ) : (
                    <span className="text-small fgColor-muted text-italic">Administrators can enable this feature in this repository&apos;s settings</span>
                  )
                }
              />
              <Row
                name="Code scanning alerts"
                state={s.codeScanning ? 'enabled' : 'needs_setup'}
                description="Automatically detect common vulnerability and coding errors"
                action={s.codeScanning ? <RLink to={codeScanningListPath(loc)}>View alerts</RLink> : <span className="text-small fgColor-muted text-italic">Code scanning is not available on this server yet</span>}
              />
              <Row
                name="Secret scanning alerts"
                state={s.secretScanning ? 'enabled' : 'disabled'}
                description="Get notified when a secret is pushed to this repository"
                action={
                  s.secretScanning ? (
                    <RLink to={secretScanningListPath(loc)}>View detected secrets</RLink>
                  ) : (
                    <span className="text-small fgColor-muted text-italic">Administrators can enable this feature in this repository&apos;s settings</span>
                  )
                }
              />
            </ul>
          </div>
        )}
      </Async>
    </>
  );
}
