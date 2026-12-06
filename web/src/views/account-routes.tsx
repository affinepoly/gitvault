/**
 * Routes of the dashboard, profile, organisation, notifications and search
 * pages, spread into `app/routes.tsx`. Static segments outrank `/:owner`, and
 * `/:owner` (one segment) does not clash with the repository `/:owner/:repo`.
 */
import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../components/lazy';

const accountPage = lazyPages(() => import('./account-pages'));
const DashboardPage = accountPage('DashboardPage');
const NotificationsPage = accountPage('NotificationsPage');
const OrgRoute = accountPage('OrgRoute');
const OwnerPage = accountPage('OwnerPage');
const SearchPage = lazyPages(() => import('./search/search-pages'))('SearchPage');

export const accountRoutes: RouteObject[] = [
  { path: '/', element: <DashboardPage /> },
  { path: '/orgs/:org', element: <OrgRoute tab="overview" /> },
  { path: '/orgs/:org/repositories', element: <OrgRoute tab="repositories" /> },
  { path: '/orgs/:org/people', element: <OrgRoute tab="people" /> },
  { path: '/orgs/:org/teams', element: <OrgRoute tab="teams" /> },
  { path: '/orgs/:org/teams/:team', element: <OrgRoute tab="teams" /> },
  { path: '/notifications', element: <NotificationsPage /> },
  { path: '/search', element: <SearchPage /> },
  { path: '/:owner', element: <OwnerPage /> },
];
