import type { RouteObject } from 'react-router-dom';
import { SettingsPlaceholder } from '../components';

/** Settings routes for actions (relative to `/{owner}/{repo}/settings`). */
export const actionsRoutes: RouteObject[] = [
  { path: 'secrets/actions/*', element: <SettingsPlaceholder title="Actions secrets and variables" /> },
  { path: 'variables/actions/*', element: <SettingsPlaceholder title="Actions secrets and variables" /> },
];
