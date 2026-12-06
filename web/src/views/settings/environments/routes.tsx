import type { RouteObject } from 'react-router-dom';

import { EditEnvironmentPage } from './EditEnvironmentPage';
import { EnvironmentsPage, NewEnvironmentPage } from './EnvironmentsPage';

/** Environments (relative to `/{owner}/{repo}/settings`), legacy URL scheme. */
export const environmentsRoutes: RouteObject[] = [
  { path: 'environments', element: <EnvironmentsPage /> },
  { path: 'environments/new', element: <NewEnvironmentPage /> },
  { path: 'environments/:name/edit', element: <EditEnvironmentPage /> },
];
