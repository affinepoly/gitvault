import type { RouteObject } from 'react-router-dom';
import { SettingsPlaceholder } from '../components';

/** Settings routes for environments (relative to `/{owner}/{repo}/settings`). */
export const environmentsRoutes: RouteObject[] = [
  { path: 'environments/*', element: <SettingsPlaceholder title="Environments" /> },
];
