import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../components/lazy';

const page = lazyPages(() => import('./security-pages'));
const AdvisoriesView = page('AdvisoriesView');
const AdvisoryView = page('AdvisoryView');
const CodeScanningAlertView = page('CodeScanningAlertView');
const CodeScanningListView = page('CodeScanningListView');
const DependabotAlertView = page('DependabotAlertView');
const DependabotListView = page('DependabotListView');
const OverviewView = page('OverviewView');
const PolicyView = page('PolicyView');
const SecretScanningAlertView = page('SecretScanningAlertView');
const SecretScanningListView = page('SecretScanningListView');
const SecurityLayout = page('SecurityLayout');

/**
 * Repository pages of this tab, relative to `/{owner}/{repo}`. Lists live in the
 * security sidebar layout; alert and advisory pages are full width, as in legacy.
 */
export const securityRoutes: RouteObject[] = [
  {
    path: 'security',
    element: <SecurityLayout />,
    children: [
      { index: true, element: <OverviewView /> },
      { path: 'policy', element: <PolicyView /> },
      { path: 'advisories', element: <AdvisoriesView /> },
      { path: 'dependabot', element: <DependabotListView /> },
      { path: 'code-scanning', element: <CodeScanningListView /> },
      { path: 'secret-scanning', element: <SecretScanningListView /> },
    ],
  },
  { path: 'security/advisories/:ghsa', element: <AdvisoryView /> },
  { path: 'security/dependabot/:number', element: <DependabotAlertView /> },
  { path: 'security/code-scanning/:number', element: <CodeScanningAlertView /> },
  { path: 'security/secret-scanning/:number', element: <SecretScanningAlertView /> },
];
