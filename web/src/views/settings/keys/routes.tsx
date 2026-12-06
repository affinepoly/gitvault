import type { RouteObject } from 'react-router-dom';
import { SettingsPlaceholder } from '../components';

/** Settings routes for keys (relative to `/{owner}/{repo}/settings`). */
export const keysRoutes: RouteObject[] = [
  { path: 'keys/*', element: <SettingsPlaceholder title="Deploy keys" /> },
];
