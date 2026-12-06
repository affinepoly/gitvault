import type { RouteObject } from 'react-router-dom';

import { AdvisoriesView } from './AdvisoriesView';
import { AdvisoryView } from './AdvisoryView';
import { CodeScanningAlertView } from './CodeScanningAlertView';
import { CodeScanningListView } from './CodeScanningListView';
import { DependabotAlertView } from './DependabotAlertView';
import { DependabotListView } from './DependabotListView';
import { OverviewView } from './OverviewView';
import { PolicyView } from './PolicyView';
import { SecretScanningAlertView } from './SecretScanningAlertView';
import { SecretScanningListView } from './SecretScanningListView';
import { SecurityLayout } from './SecurityLayout';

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
