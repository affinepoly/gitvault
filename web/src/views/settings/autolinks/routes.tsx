import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../../components/lazy';

const page = lazyPages(() => import('../settings-pages'));
const AutolinksPage = page('AutolinksPage');
const NewAutolinkPage = page('NewAutolinkPage');

/** Autolink reference settings routes (relative to `/{owner}/{repo}/settings`), as legacy `key_links`. */
export const autolinksRoutes: RouteObject[] = [
  { path: 'key_links', element: <AutolinksPage /> },
  { path: 'key_links/new', element: <NewAutolinkPage /> },
];
