import { PlayIcon } from '@primer/octicons-react';
import type { RouteObject } from 'react-router-dom';
import { NotAvailableYet } from '../repo-tabs/Unavailable';
import { lazyPages } from '../../components/lazy';

const page = lazyPages(() => import('./actions-pages'));
const ActionsWorkflowsView = page('ActionsWorkflowsView');
const JobLogs = page('JobLogs');
const RunLayout = page('RunLayout');
const RunSummary = page('RunSummary');

/** Repository pages of this tab, relative to `/{owner}/{repo}` (legacy `actions#...` routes). */
export const actionsRoutes: RouteObject[] = [
  { path: 'actions', element: <ActionsWorkflowsView /> },
  { path: 'actions/workflows/:workflowFileName/*', element: <ActionsWorkflowsView /> },
  {
    path: 'actions/runs/:runId',
    element: <RunLayout />,
    children: [
      { index: true, element: <RunSummary /> },
      { path: 'job/:jobId', element: <JobLogs /> },
    ],
  },
  {
    // Caches, usage, new workflow, …: linked from the sidebar, not ported yet.
    path: 'actions/*',
    element: (
      <div className="py-4">
        <NotAvailableYet what="This Actions page" icon={PlayIcon} />
      </div>
    ),
  },
];
