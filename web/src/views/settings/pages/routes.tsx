import type { RouteObject } from 'react-router-dom';

import { PagesPage } from './PagesPage';

/** GitVault Pages settings (relative to `/{owner}/{repo}/settings`). */
export const pagesRoutes: RouteObject[] = [{ path: 'pages', element: <PagesPage /> }];
