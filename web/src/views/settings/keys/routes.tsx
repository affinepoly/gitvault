import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../../components/lazy';

const page = lazyPages(() => import('../settings-pages'));
const DeployKeysPage = page('DeployKeysPage');
const NewDeployKeyPage = page('NewDeployKeyPage');

/** Deploy key settings routes (relative to `/{owner}/{repo}/settings`). */
export const keysRoutes: RouteObject[] = [
  { path: 'keys', element: <DeployKeysPage /> },
  { path: 'keys/new', element: <NewDeployKeyPage /> },
];
