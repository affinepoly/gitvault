import type { RouteObject } from 'react-router-dom';

import { SettingsLayout } from './SettingsLayout';
import { SettingsPlaceholder } from './components';
import { AccessPage } from './access/AccessPage';
import { GeneralPage } from './general/GeneralPage';
import { TransferPage } from './general/TransferPage';
import { NotificationsPage } from './notifications/NotificationsPage';
import { actionsRoutes } from './actions/routes';
import { autolinksRoutes } from './autolinks/routes';
import { environmentsRoutes } from './environments/routes';
import { hooksRoutes } from './hooks/routes';
import { keysRoutes } from './keys/routes';
import { pagesRoutes } from './pages/routes';
import { rulesRoutes } from './rules/routes';

/**
 * Repository settings (`/{owner}/{repo}/settings/...`), one child route per legacy settings page;
 * each area keeps its routes in its own folder. Added to `repoChildRoutes` as one entry.
 */
export const settingsRoute: RouteObject = {
  path: 'settings',
  element: <SettingsLayout />,
  children: [
    { index: true, element: <GeneralPage /> },
    { path: 'access', element: <AccessPage /> },
    { path: 'notifications', element: <NotificationsPage /> },
    { path: 'notifications/edit', element: <NotificationsPage edit /> },
    { path: 'transfer', element: <TransferPage /> },
    ...rulesRoutes,
    ...hooksRoutes,
    ...keysRoutes,
    ...autolinksRoutes,
    ...actionsRoutes,
    ...environmentsRoutes,
    ...pagesRoutes,
    { path: 'actions', element: <SettingsPlaceholder title="Actions permissions" /> },
    { path: 'actions/runners', element: <SettingsPlaceholder title="Runners" /> },
    { path: 'security_analysis', element: <SettingsPlaceholder title="Advanced Security" /> },
    { path: 'installations', element: <SettingsPlaceholder title="Installed GitVault Apps" /> },
    { path: 'custom_properties', element: <SettingsPlaceholder title="Custom properties" /> },
    { path: '*', element: <SettingsPlaceholder title="Settings" /> },
  ],
};
