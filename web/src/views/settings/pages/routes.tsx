import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../../components/lazy';

const page = lazyPages(() => import('../settings-pages'));
const PagesPage = page('PagesPage');

/** GitVault Pages settings (relative to `/{owner}/{repo}/settings`). */
export const pagesRoutes: RouteObject[] = [{ path: 'pages', element: <PagesPage /> }];
