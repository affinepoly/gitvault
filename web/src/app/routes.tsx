import { Navigate, type RouteObject } from 'react-router-dom';
import { LegacyRepoRedirect } from '../repos/LegacyRepoRedirect';
import { repoRoutes } from '../repos/routes';
import { NotFound } from '../views/NotFound';
import { lazyPages } from '../components/lazy';
import { SignIn } from '../views/signin/SignIn';
import { accountRoutes } from '../views/account-routes';

const page = lazyPages(() => import('../views/signin/signin-pages'));
const TokenSignIn = page('TokenSignIn');
const TwoFactor = page('TwoFactor');
const TwoFactorRecovery = page('TwoFactorRecovery');
const PasswordResetRequest = page('PasswordResetRequest');
const PasswordResetEdit = page('PasswordResetEdit');
const OAuthAuthorize = page('OAuthAuthorize');
const SessionsPage = page('SessionsPage');
const SessionPage = page('SessionPage');
const TwoFactorSettings = page('TwoFactorSettings');
const ssoPage = lazyPages(() => import('../views/sso/sso-pages'));
const SsoPrompt = ssoPage('SsoPrompt');
const SsoRecover = ssoPage('SsoRecover');
const OrgSecuritySettings = ssoPage('OrgSecuritySettings');

/**
 * Route table of the app (browser paths, as the legacy web routes). Feature folders export their own `RouteObject[]` and are
 * spread in here; static segments (`/settings`, `/notifications`, ...) outrank the
 * `/:owner/:repo` pattern, so they can be added in any order. See web/README.md, "App frame".
 */
export const appRoutes: RouteObject[] = [
  // Web sign-in (crates/api/gitvault-web-signin) and the personal settings it serves.
  { path: '/login', element: <SignIn /> },
  { path: '/login/token', element: <TokenSignIn /> },
  { path: '/login/oauth/authorize', element: <OAuthAuthorize /> },
  { path: '/sessions/two-factor', element: <TwoFactor /> },
  { path: '/sessions/two-factor/recovery', element: <TwoFactorRecovery /> },
  { path: '/password_reset', element: <PasswordResetRequest /> },
  { path: '/password_reset/:token', element: <PasswordResetEdit /> },
  { path: '/settings/sessions', element: <SessionsPage /> },
  { path: '/settings/sessions/:id', element: <SessionPage /> },
  { path: '/settings/security', element: <TwoFactorSettings /> },
  { path: '/settings/two_factor_authentication', element: <TwoFactorSettings /> },
  { path: '/signin', element: <Navigate to="/login" replace /> },
  // Organization and enterprise single sign-on (crates/api/gitvault-web-sso).
  { path: '/orgs/:org/sso', element: <SsoPrompt /> },
  { path: '/orgs/:org/sso/recover', element: <SsoRecover /> },
  { path: '/enterprises/:id/sso', element: <SsoPrompt /> },
  { path: '/enterprises/:id/sso/recover', element: <SsoRecover /> },
  { path: '/organizations/:org/settings/security', element: <OrgSecuritySettings /> },
  // Old `#/repo/{id}/{tab}?…` links (the hash is moved to the path on load).
  { path: '/repo/:id/:tab?', element: <LegacyRepoRedirect /> },
  ...repoRoutes,
  ...accountRoutes,
  { path: '*', element: <NotFound /> },
];
