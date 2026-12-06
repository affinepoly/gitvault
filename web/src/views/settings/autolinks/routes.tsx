import type { RouteObject } from 'react-router-dom';
import { SettingsPlaceholder } from '../components';

/** Settings routes for autolinks (relative to `/{owner}/{repo}/settings`). */
export const autolinksRoutes: RouteObject[] = [
  { path: 'key_links', element: <SettingsPlaceholder title="Autolink references" /> },
];
