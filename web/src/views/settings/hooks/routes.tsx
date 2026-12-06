import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../../components/lazy';

const page = lazyPages(() => import('../settings-pages'));
const HookPage = page('HookPage');
const NewHookPage = page('NewHookPage');
const HooksPage = page('HooksPage');

/** Webhook settings routes (relative to `/{owner}/{repo}/settings`), as the legacy hooks routes. */
export const hooksRoutes: RouteObject[] = [
  { path: 'hooks', element: <HooksPage /> },
  { path: 'hooks/new', element: <NewHookPage /> },
  { path: 'hooks/:id', element: <HookPage tab="settings" /> },
  { path: 'hooks/:id/deliveries', element: <HookPage tab="deliveries" /> },
];
