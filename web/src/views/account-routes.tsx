/**
 * Routes of the dashboard, profile, organisation, notifications and search
 * pages, spread into `app/routes.tsx`. Static segments outrank `/:owner`, and
 * `/:owner` (one segment) does not clash with the repository `/:owner/:repo`.
 */
import type { RouteObject } from 'react-router-dom';
import { DashboardPage } from './dashboard/DashboardPage';

export const accountRoutes: RouteObject[] = [{ path: '/', element: <DashboardPage /> }];
