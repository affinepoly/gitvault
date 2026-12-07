/**
 * Dependency graph (`/{owner}/{repo}/network/dependencies`, `/network/dependents`,
 * `/network/dependabot`). Server-rendered in legacy, rebuilt with Primer React from
 * /work/decoded/app/views/network/dependencies/index.html.erb and _dependency_tabs.erb:
 * Subhead "Dependency graph" with the last update, the TabNav (Dependencies, Dependents for
 * public repositories, Dependabot) with "Export SBOM" at the right, the search field, and a
 * BorderBox whose header shows the package icon + "N Total" and an ecosystem select, one row per
 * package (DependencyGraph::SearchResultComponent: package name, version, ecosystem, license).
 *
 * Data: `GET /repos/{o}/{r}/dependency-graph/sbom` (SPDX 2.3), the only dependency endpoint in
 * REST; the rows are its packages (no manifest paths, no vulnerability alerts per row, no
 * sub-dependency expansion). Export SBOM downloads that JSON. Dependents and Dependabot have no
 * REST source: calm "not available yet" states. Search and ecosystem filter run client-side.
 */
import { DownloadIcon, PackageIcon, SearchIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Button, Label, TextInput } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Blankslate } from '@primer/react/experimental';
import { clsx } from 'clsx';
import { useMemo, useState } from 'react';
import { Link as RouterLink, useLocation } from 'react-router-dom';
import { useApi } from '../../app/ApiContext';
import { repoPath } from '../../app/paths';
import { dependenciesFromSbom, getSbom, type Sbom } from '../../api/insights';
import { useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { NotAvailableYet, TabAsync } from '../repo-tabs/Unavailable';
import styles from './Insights.module.css';

const ECOSYSTEMS: Record<string, string> = {
  npm: 'npm',
  cargo: 'Rust',
  pypi: 'pip',
  gem: 'RubyGems',
  maven: 'Maven',
  nuget: 'NuGet',
  golang: 'Go',
  composer: 'Composer',
  githubactions: 'Actions',
  swift: 'Swift',
  pub: 'Pub',
};
const ecoName = (e: string) => ECOSYSTEMS[e] ?? e;

function downloadJson(name: string, data: unknown) {
  const url = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

function Tabs({ sbom }: { sbom: Sbom | null }) {
  const { loc, repo } = useCurrentRepo();
  const { pathname } = useLocation();
  const base = `${repoPath(loc)}/network`;
  const tabs = [
    { label: 'Dependencies', to: `${base}/dependencies` },
    ...(repo.private ? [] : [{ label: 'Dependents', to: `${base}/dependents` }]),
    { label: 'Dependabot', to: `${base}/dependabot` },
  ];
  return (
    <nav className={styles.tabnav} aria-label="Dependency Insights menu">
      <div className={styles.tabnavTabs}>
        {tabs.map((t) => (
          <RouterLink key={t.to} to={t.to} className={styles.tabnavTab} aria-current={pathname === t.to ? 'page' : undefined}>
            {t.label}
          </RouterLink>
        ))}
      </div>
      {sbom ? (
        <div className={styles.tabnavExtra}>
          <Button leadingVisual={DownloadIcon} aria-label="Export SBOM" onClick={() => downloadJson(`${loc.owner}_${loc.repo}.spdx.json`, sbom)}>
            <span className="d-none d-md-inline">Export SBOM</span>
          </Button>
        </div>
      ) : null}
    </nav>
  );
}

function Subhead({ updated }: { updated?: string }) {
  return (
    <div className={styles.subhead}>
      <h2 className={styles.subheadHeading}>Dependency graph</h2>
      {updated ? (
        <div className={styles.subheadDescription}>
          Last updated <RelativeTime datetime={updated} />
        </div>
      ) : null}
    </div>
  );
}

function Dependencies({ sbom }: { sbom: Sbom }) {
  const rows = useMemo(() => dependenciesFromSbom(sbom), [sbom]);
  const [query, setQuery] = useState('');
  const [eco, setEco] = useState<string | null>(null);
  const ecos = useMemo(() => [...new Set(rows.map((r) => r.ecosystem).filter(Boolean))].sort(), [rows]);
  const q = query.trim().toLowerCase();
  const shown = rows.filter((r) => (!eco || r.ecosystem === eco) && (!q || r.name.toLowerCase().includes(q)));

  return (
    <>
      <div className="mb-3">
        <TextInput leadingVisual={SearchIcon} aria-label="Search all dependencies" placeholder="Search all dependencies" value={query} onChange={(e) => setQuery(e.target.value)} block />
      </div>
      {rows.length === 0 ? (
        <Blankslate border spacious>
          <Blankslate.Visual>
            <PackageIcon size="medium" />
          </Blankslate.Visual>
          <Blankslate.Heading>No dependencies found</Blankslate.Heading>
          <Blankslate.Description>No manifest or lock file with dependencies was found in this repository.</Blankslate.Description>
        </Blankslate>
      ) : shown.length === 0 ? (
        <Blankslate border>
          <Blankslate.Heading>No dependencies match {query ? `“${query}”` : 'this filter'}</Blankslate.Heading>
        </Blankslate>
      ) : (
        <div className={styles.box}>
          <div className={styles.boxHeader}>
            <div className="d-flex flex-items-center text-bold" style={{ gap: 'var(--base-size-4)' }}>
              <PackageIcon /> {shown.length.toLocaleString()} Total
            </div>
            <ActionMenu>
              <ActionMenu.Button size="small" variant="invisible">
                Ecosystem{eco ? `: ${ecoName(eco)}` : ''}
              </ActionMenu.Button>
              <ActionMenu.Overlay width="small">
                <ActionList selectionVariant="single">
                  <ActionList.Item selected={!eco} onSelect={() => setEco(null)}>
                    All ecosystems
                  </ActionList.Item>
                  {ecos.map((e) => (
                    <ActionList.Item key={e} selected={eco === e} onSelect={() => setEco(e)}>
                      {ecoName(e)}
                    </ActionList.Item>
                  ))}
                </ActionList>
              </ActionMenu.Overlay>
            </ActionMenu>
          </div>
          <ul>
            {shown.map((d) => (
              <li key={d.id} className={clsx(styles.boxRow, 'd-flex flex-items-center')}>
                <PackageIcon className="color-fg-muted mr-2 flex-shrink-0" />
                <div className="flex-auto min-width-0">
                  <span className="f5 text-bold">{d.name}</span> <span className="color-fg-muted f6">{d.version}</span>
                  <div className="color-fg-muted f6 mt-1">{ecoName(d.ecosystem) || 'Unknown ecosystem'}</div>
                </div>
                {d.license ? (
                  <Label variant="secondary" className="ml-2 flex-shrink-0">
                    {d.license}
                  </Label>
                ) : null}
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}

export function DependencyGraphPage({ tab }: { tab: 'dependencies' | 'dependents' | 'dependabot' }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const state = useAsync(() => getSbom(api, loc.owner, loc.repo), [api, loc.owner, loc.repo]);
  const sbom = state.status === 'ok' ? state.data : null;
  return (
    <div>
      <Subhead updated={sbom?.sbom.creationInfo.created} />
      <Tabs sbom={sbom} />
      {tab === 'dependencies' ? (
        <TabAsync state={state} what="The dependency graph" icon={PackageIcon}>
          {(s) => <Dependencies sbom={s} />}
        </TabAsync>
      ) : tab === 'dependents' ? (
        <NotAvailableYet what="Dependents" icon={PackageIcon}>
          Repositories and packages that depend on this repository need the dependency graph service, which this GitVault server does not run yet.
        </NotAvailableYet>
      ) : (
        <NotAvailableYet what="Dependabot version updates" icon={PackageIcon}>
          Dependabot update jobs are not run by this GitVault server yet.
        </NotAvailableYet>
      )}
    </div>
  );
}
