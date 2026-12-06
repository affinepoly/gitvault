import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../../components/lazy';

const page = lazyPages(() => import('../settings-pages'));
const EditEnvironmentPage = page('EditEnvironmentPage');
const EnvironmentsPage = page('EnvironmentsPage');
const NewEnvironmentPage = page('NewEnvironmentPage');

/** Environments (relative to `/{owner}/{repo}/settings`), legacy URL scheme. */
export const environmentsRoutes: RouteObject[] = [
  { path: 'environments', element: <EnvironmentsPage /> },
  { path: 'environments/new', element: <NewEnvironmentPage /> },
  { path: 'environments/:name/edit', element: <EditEnvironmentPage /> },
];
