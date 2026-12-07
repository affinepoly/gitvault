/**
 * Repository security advisory (`/{owner}/{repo}/security/advisories/{ghsa}`),
 * after /work/decoded/app/views/repos/advisories/show_wrapper.html.erb (crumbs
 * repo / Security / Advisories / GHSA id), _title (gh-header title, state badge,
 * meta line), _show + _published_advisory (affected products Box, description)
 * and the sidebar partials (Severity with CVSS, CVE ID, Weaknesses, Credits).
 * Read only: editing, the collaborator timeline, merge/publish boxes need endpoints
 * that do not exist yet. Data: `GET /repos/{o}/{r}/security-advisories/{ghsa}` (mocked).
 */
import { PackageIcon, ShieldIcon } from '@primer/octicons-react';
import { Breadcrumbs, Heading, Link, StateLabel } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Link as RouterLink, useParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { repoPath } from '../../app/paths';
import { getAdvisory, type RepositoryAdvisory } from '../../api/security';
import { useAsync } from '../../components/common';
import { CweItem } from '../../legacy/platform-patterns/AlertPageSidebar/CweItem';
import { UserAvatar } from '../../shell/UserAvatar';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync } from '../repo-tabs/Unavailable';
import { AdvisorySeverityLabel } from './AdvisoriesView';
import { advisoriesPath, securityPath } from './paths';
import { ShowContainer } from './SecurityLayout';
import { SecurityMarkdown } from './SecurityMarkdown';
import styles from './Security.module.css';

const STATE_LABEL: Record<RepositoryAdvisory['state'], string> = { published: 'Published', closed: 'Closed', withdrawn: 'Withdrawn', draft: 'Draft', triage: 'Triage' };

function SidebarItem({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="pb-3 mb-3 border-bottom">
      <Heading as="h3" className="f6 mb-2">
        {title}
      </Heading>
      {children}
    </div>
  );
}

function Advisory({ a }: { a: RepositoryAdvisory }) {
  const { loc } = useCurrentRepo();
  const author = a.publisher ?? a.author;
  return (
    <>
      <div className="pb-3 mb-3 border-bottom">
        <h1 className="h2 text-normal wb-break-word">{a.summary}</h1>
        <div style={{ gap: 'var(--base-size-8)' }} className="d-flex flex-items-center flex-wrap mt-2">
          <StateLabel status={a.state === 'published' ? 'open' : a.state === 'draft' || a.state === 'triage' ? 'draft' : 'closed'}>{STATE_LABEL[a.state]}</StateLabel>
          <span className="fgColor-muted">
            {author && (
              <Link as={RouterLink} to={`/${encodeURIComponent(author.login)}`} muted className="text-bold">
                {author.login}
              </Link>
            )}{' '}
            {a.state === 'published' && a.published_at ? (
              <>
                published {a.ghsa_id} <RelativeTime datetime={a.published_at} />
              </>
            ) : (
              <>
                opened {a.ghsa_id} <RelativeTime datetime={a.created_at} />
              </>
            )}
          </span>
        </div>
      </div>
      <div className="d-flex flex-column flex-md-row">
        <div className="col-12 col-md-9">
          <div className={styles.Box}>
            <div className={styles.BoxBody}>
              <div className={`${styles.PackageGrid} text-small fgColor-muted mb-1`}>
                <div>Package</div>
                <div>Affected versions</div>
                <div>Patched versions</div>
              </div>
              {(a.vulnerabilities?.length ? a.vulnerabilities : [{ package: null, vulnerable_version_range: null, patched_versions: null, vulnerable_functions: null }]).map((v, i) => (
                <div key={i} className={`${styles.PackageGrid} ${i ? 'pt-2' : ''}`}>
                  <div className={styles.PackageCell}>
                    <PackageIcon className="fgColor-muted mr-1" />
                    <span className="text-bold">{v.package?.name ?? 'No package listed'}</span>
                    {v.package && <span className="fgColor-muted ml-1">({v.package.ecosystem})</span>}
                  </div>
                  <div className="text-mono wb-break-word">{v.vulnerable_version_range || 'Unknown'}</div>
                  <div className="text-mono wb-break-word">{v.patched_versions || <span className="fgColor-muted">None</span>}</div>
                </div>
              ))}
            </div>
          </div>
          <div className="mt-4">
            <Heading as="h2" className="f4 mb-2">
              Description
            </Heading>
            {a.description ? <SecurityMarkdown source={a.description} /> : <p className="fgColor-muted">No description provided.</p>}
          </div>
        </div>
        <div className="col-12 col-md-3 pl-md-4 mt-3 mt-md-0">
          <SidebarItem title="Severity">
            <div style={{ gap: 'var(--base-size-8)' }} className="d-flex flex-items-center">
              <AdvisorySeverityLabel severity={a.severity} size="large" />
              {a.cvss?.score != null && <span>{a.cvss.score.toFixed(1)} / 10</span>}
            </div>
            {a.cvss?.vector_string && <div className="mt-2 text-small text-mono fgColor-muted wb-break-all">{a.cvss.vector_string}</div>}
          </SidebarItem>
          <SidebarItem title="CVE ID">
            <div className="fgColor-muted">{a.cve_id || 'No known CVE'}</div>
          </SidebarItem>
          <SidebarItem title="Weaknesses">
            {a.cwes?.length ? (
              a.cwes.map((c) => <CweItem key={c.cwe_id} number={Number(c.cwe_id.replace(/\D/g, ''))} name={c.name} />)
            ) : (
              <div className="fgColor-muted">No CWEs</div>
            )}
          </SidebarItem>
          {a.credits_detailed && a.credits_detailed.length > 0 && (
            <SidebarItem title="Credits">
              <ul className="list-style-none">
                {a.credits_detailed.map((c) => (
                  <li style={{ gap: 'var(--base-size-8)' }} key={c.user.login} className="d-flex flex-items-center py-1">
                    <UserAvatar login={c.user.login} src={c.user.avatar_url} size={20} />
                    <Link as={RouterLink} to={`/${encodeURIComponent(c.user.login)}`} className="text-bold fgColor-default">
                      {c.user.login}
                    </Link>
                    <span className="fgColor-muted text-small text-capitalize">{c.type.replace(/_/g, ' ')}</span>
                  </li>
                ))}
              </ul>
            </SidebarItem>
          )}
          <p className="text-small fgColor-muted">
            Back to <Link as={RouterLink} to={advisoriesPath(loc)}>all advisories</Link>
          </p>
        </div>
      </div>
    </>
  );
}

export function AdvisoryView() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const { ghsa = '' } = useParams();
  const state = useAsync(() => getAdvisory(api, loc.owner, loc.repo, ghsa), [api, loc.owner, loc.repo, ghsa]);
  return (
    <ShowContainer>
      <header className="mb-3 mt-3">
        <Breadcrumbs>
          <Breadcrumbs.Item as={RouterLink} to={repoPath(loc)}>
            {loc.repo}
          </Breadcrumbs.Item>
          <Breadcrumbs.Item as={RouterLink} to={securityPath(loc)}>
            Security
          </Breadcrumbs.Item>
          <Breadcrumbs.Item as={RouterLink} to={advisoriesPath(loc)}>
            Advisories
          </Breadcrumbs.Item>
          <Breadcrumbs.Item selected>{ghsa}</Breadcrumbs.Item>
        </Breadcrumbs>
      </header>
      <TabAsync state={state} what="This advisory" icon={ShieldIcon} label="Loading advisory…">
        {(a) => <Advisory a={a} />}
      </TabAsync>
    </ShowContainer>
  );
}
