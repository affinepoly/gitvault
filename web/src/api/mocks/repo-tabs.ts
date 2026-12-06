/**
 * Dev mock routes for the Actions, Projects, Wiki, Security and Insights tabs
 * (VITE_GITVAULT_MOCK=1). One module per tab under ./repo-tabs/; loaded lazily
 * from main.tsx so the fixtures stay out of normal builds. They match any
 * `/repos/{owner}/{repo}`, so they work with whatever repository the server has.
 */
import { registerMockRoutes } from '../../mock';
import { actionsMockRoutes } from './repo-tabs/actions';
import { insightsMockRoutes } from './repo-tabs/insights';
import { projectsMockRoutes } from './repo-tabs/projects';
import { securityMockRoutes } from './repo-tabs/security';
import { wikiMockRoutes } from './repo-tabs/wiki';

export function registerRepoTabMocks(): void {
  registerMockRoutes([...actionsMockRoutes, ...insightsMockRoutes, ...securityMockRoutes, ...wikiMockRoutes, ...projectsMockRoutes]);
}
