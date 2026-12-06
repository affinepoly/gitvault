import type { RouteObject } from 'react-router-dom';
import { LegacyRepoRedirect } from '../repos/LegacyRepoRedirect';
import { repoRoutes } from '../repos/routes';
import { NotFound } from '../views/NotFound';
import { SignIn } from '../views/SignIn';
import { accountRoutes } from '../views/account-routes';

/**
 * Route table of the app (hash routes). Feature folders export their own `RouteObject[]` and are
 * spread in here; static segments (`/settings`, `/notifications`, ...) outrank the
 * `/:owner/:repo` pattern, so they can be added in any order. See web/README.md, "App frame".
 */
export const appRoutes: RouteObject[] = [
  { path: '/signin', element: <SignIn /> },
  // Old `#/repo/{id}/{tab}?…` links.
  { path: '/repo/:id/:tab?', element: <LegacyRepoRedirect /> },
  ...repoRoutes,
  ...accountRoutes,
  { path: '*', element: <NotFound /> },
];
