/**
 * Security tab frame: the legacy server-rendered sidebar layout
 * (/work/decoded/app/views/layouts/repository/_security.html.erb) with the
 * navigation of views/navigation/repository/_security.html.erb (Primer NavList:
 * Overview; Vulnerability alerts: Dependabot, Code scanning, Secret scanning
 * with open counts; Reporting: Policy, Advisories). Campaigns, bypass requests,
 * code quality and malware alerts are not shown (no backend).
 *
 * The counts are the open alert totals (`per_page=1` + `Link: rel="last"`); an
 * endpoint that is not served shows no counter.
 */
import { CodescanIcon, DependabotIcon, HomeIcon, KeyIcon, LawIcon, ShieldIcon, type Icon } from '@primer/octicons-react';
import { CounterLabel, NavList } from '@primer/react';
import type { ReactNode } from 'react';
import { Link, Outlet, useLocation } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { openAlertCount } from '../../api/security';
import { useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { advisoriesPath, codeScanningListPath, dependabotListPath, policyPath, secretScanningListPath, securityPath } from './paths';
import styles from './Security.module.css';

function Item({ to, icon: IconC, current, count, children }: { to: string; icon: Icon; current: boolean; count?: number | null; children: ReactNode }) {
  return (
    <NavList.Item as={Link} to={to} aria-current={current ? 'page' : undefined}>
      <NavList.LeadingVisual>
        <IconC />
      </NavList.LeadingVisual>
      {children}
      {typeof count === 'number' && count > 0 ? (
        <NavList.TrailingVisual>
          <CounterLabel>{count.toLocaleString()}</CounterLabel>
        </NavList.TrailingVisual>
      ) : null}
    </NavList.Item>
  );
}

export function SecurityLayout() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const { pathname } = useLocation();
  const base = securityPath(loc);
  const sub = pathname.startsWith(base) ? pathname.slice(base.length).replace(/^\//, '').split('/')[0] : '';

  const counts = useAsync(
    () =>
      Promise.all([openAlertCount(api, loc.owner, loc.repo, 'dependabot'), openAlertCount(api, loc.owner, loc.repo, 'code-scanning'), openAlertCount(api, loc.owner, loc.repo, 'secret-scanning')]),
    [api, loc.owner, loc.repo, pathname],
  );
  const [dependabot, codeScanning, secrets] = counts.status === 'ok' ? counts.data : [null, null, null];

  return (
    <div className={styles.Layout}>
      <h1 className="sr-only">
        Security: {loc.owner}/{loc.repo}
      </h1>
      <div className={styles.Sidebar}>
        <h2 className="f3 px-2 pb-2" id="security-nav-heading">
          Security
        </h2>
        <NavList aria-labelledby="security-nav-heading">
          <Item to={base} icon={HomeIcon} current={sub === ''}>
            Overview
          </Item>
          <NavList.Group title="Vulnerability alerts">
            <Item to={dependabotListPath(loc)} icon={DependabotIcon} current={sub === 'dependabot'} count={dependabot}>
              Dependabot
            </Item>
            <Item to={codeScanningListPath(loc)} icon={CodescanIcon} current={sub === 'code-scanning'} count={codeScanning}>
              Code scanning
            </Item>
            <Item to={secretScanningListPath(loc)} icon={KeyIcon} current={sub === 'secret-scanning'} count={secrets}>
              Secret scanning
            </Item>
          </NavList.Group>
          <NavList.Group title="Reporting">
            <Item to={policyPath(loc)} icon={LawIcon} current={sub === 'policy'}>
              Policy
            </Item>
            <Item to={advisoriesPath(loc)} icon={ShieldIcon} current={sub === 'advisories'}>
              Advisories
            </Item>
          </NavList.Group>
        </NavList>
      </div>
      <div className={styles.Main}>
        <div className={styles.MainInner}>
          <Outlet />
        </div>
      </div>
    </div>
  );
}

/** Primer::Beta::Subhead with `hide_border`. */
export function Subhead({ children, actions }: { children: ReactNode; actions?: ReactNode }) {
  return (
    <div className={styles.Subhead}>
      <h2 className={styles.SubheadHeading}>{children}</h2>
      {actions}
    </div>
  );
}

/** Container of the full-width alert pages (code scanning show: `container-xl px-3 px-lg-4 mt-3 mt-lg-4`). */
export function ShowContainer({ children }: { children: ReactNode }) {
  return <div className="container-xl px-3 px-md-4 px-lg-5 pt-3 pt-lg-4 pb-6">{children}</div>;
}

/** Repos::Security::SecurityShowPageComponent: header row, then main + right sidebar. */
export function ShowPage({ header, main, sidebar }: { header: ReactNode; main: ReactNode; sidebar: ReactNode }) {
  return (
    <ShowContainer>
      <div className="mb-4">{header}</div>
      <div className={styles.ShowPage}>
        <div>{main}</div>
        <div className={styles.ShowSidebar}>{sidebar}</div>
      </div>
    </ShowContainer>
  );
}
