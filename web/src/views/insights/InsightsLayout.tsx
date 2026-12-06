/**
 * Insights frame, after the server-rendered legacy layout
 * (/work/decoded/app/views/layouts/repository/_insights.html.erb): `container-xl` with responsive
 * padding and `mt-4`, a Primer Layout with the Insights menu in the sidebar
 * (app/views/navigation/repository/_graphs.html.erb) and the page in the main column, plus the
 * screen-reader `h1 Insights: owner/repo`.
 *
 * The legacy `.menu` list is a global class removed from @primer/css 22; the menu is a Primer
 * NavList, as in the React insights side nav (packages/insights-sidenav). Community, Community
 * standards, Actions metrics and People are omitted (no backend). Layout CSS is
 * InsightsLayout.module.css (Primer Layout sidebar widths and gutters).
 */
import { NavList } from '@primer/react';
import { Outlet, useLocation } from 'react-router-dom';
import { repoPath } from '../../app/paths';
import { useCurrentRepo } from '../../repos/RepoContext';
import styles from './InsightsLayout.module.css';

const ITEMS: Array<{ label: string; path: string; match: RegExp }> = [
  { label: 'Pulse', path: 'pulse', match: /\/pulse$/ },
  { label: 'Contributors', path: 'graphs/contributors', match: /\/graphs\/contributors$/ },
  { label: 'Traffic', path: 'graphs/traffic', match: /\/graphs\/traffic$/ },
  { label: 'Commits', path: 'graphs/commit-activity', match: /\/graphs\/commit-activity$/ },
  { label: 'Code frequency', path: 'graphs/code-frequency', match: /\/graphs\/code-frequency$/ },
  { label: 'Dependency graph', path: 'network/dependencies', match: /\/network\/(dependencies|dependents|dependabot)$/ },
  { label: 'Network', path: 'network', match: /\/network$/ },
  { label: 'Forks', path: 'forks', match: /\/forks$/ },
];

export function InsightsLayout() {
  const { loc } = useCurrentRepo();
  const { pathname } = useLocation();
  const base = repoPath(loc);
  return (
    <div className="clearfix container-xl px-3 px-md-4 px-lg-5 mt-4">
      <h1 className="sr-only">
        Insights: {loc.owner}/{loc.repo}
      </h1>
      <div className={styles.layout}>
        <div className={styles.sidebar}>
          <NavList aria-label="Insights">
            {ITEMS.map((i) => (
              <NavList.Item key={i.path} href={`#${base}/${i.path}`} aria-current={i.match.test(pathname) ? 'page' : undefined}>
                {i.label}
              </NavList.Item>
            ))}
          </NavList>
        </div>
        <div className={styles.main}>
          <Outlet />
        </div>
      </div>
    </div>
  );
}
