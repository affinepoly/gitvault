/**
 * Dev mock routes for the repository settings pages (VITE_GITVAULT_MOCK=1), one module per
 * settings area. Registered from main.tsx before the issue mocks, so the settings repository
 * fixture (admin permissions, merge settings) answers `GET /repos/{o}/{r}`.
 */
import { registerMockRoutes } from '../../../mock';
import { actionsMockRoutes } from './actions';
import { hooksMockRoutes } from './hooks';
import { keysMockRoutes } from './keys';
import { pagesMockRoutes } from './pages';
import { repoSettingsMockRoutes } from './repo';
import { rulesMockRoutes } from './rules';

export function registerSettingsMocks(): void {
  registerMockRoutes([...rulesMockRoutes, ...hooksMockRoutes, ...keysMockRoutes, ...actionsMockRoutes, ...pagesMockRoutes, ...repoSettingsMockRoutes]);
}
