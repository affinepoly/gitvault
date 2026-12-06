import type { RouteObject } from 'react-router-dom';
import { SettingsPlaceholder } from '../components';

/** Settings routes for pages (relative to `/{owner}/{repo}/settings`). */
export const pagesRoutes: RouteObject[] = [
  { path: 'pages', element: <SettingsPlaceholder title="GitVault Pages" /> },
];
