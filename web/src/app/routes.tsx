import { Navigate, type RouteObject } from 'react-router-dom';
import { LegacyRepoRedirect } from '../repos/LegacyRepoRedirect';
import { repoRoutes } from '../repos/routes';
import { NotFound } from '../views/NotFound';
import { SignIn } from '../views/SignIn';
import { accountRoutes } from '../views/account-routes';

/**
 * Route table of the app (browser paths, as the legacy web routes). Feature folders export their own `RouteObject[]` and are
 * spread in here; static segments (`/settings`, `/notifications`, ...) outrank the
 * `/:owner/:repo` pattern, so they can be added in any order. See web/README.md, "App frame".
 */
export const appRoutes: RouteObject[] = [
  { path: '/login', element: <SignIn /> },
  { path: '/signin', element: <Navigate to="/login" replace /> },
  // Old `#/repo/{id}/{tab}?…` links (the hash is moved to the path on load).
  { path: '/repo/:id/:tab?', element: <LegacyRepoRedirect /> },
  ...repoRoutes,
  ...accountRoutes,
  { path: '*', element: <NotFound /> },
];
