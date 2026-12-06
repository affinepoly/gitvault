import type { RouteObject } from 'react-router-dom';
import { AutolinksPage, NewAutolinkPage } from './AutolinksPage';

/** Autolink reference settings routes (relative to `/{owner}/{repo}/settings`), as legacy `key_links`. */
export const autolinksRoutes: RouteObject[] = [
  { path: 'key_links', element: <AutolinksPage /> },
  { path: 'key_links/new', element: <NewAutolinkPage /> },
];
