import type { RouteObject } from 'react-router-dom';
import { DeployKeysPage, NewDeployKeyPage } from './DeployKeysPage';

/** Deploy key settings routes (relative to `/{owner}/{repo}/settings`). */
export const keysRoutes: RouteObject[] = [
  { path: 'keys', element: <DeployKeysPage /> },
  { path: 'keys/new', element: <NewDeployKeyPage /> },
];
