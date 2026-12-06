import type { RouteObject } from 'react-router-dom';
import { SettingsPlaceholder } from '../components';

/** Settings routes for hooks (relative to `/{owner}/{repo}/settings`). */
export const hooksRoutes: RouteObject[] = [
  { path: 'hooks/*', element: <SettingsPlaceholder title="Webhooks" /> },
];
