/**
 * Dev mock routes for the issue and pull request endpoints (VITE_GITVAULT_MOCK=1).
 * Loaded lazily from main.tsx so the fixtures stay out of normal builds.
 */
import { registerMockRoutes } from '../../mock';
import { issueMockRoutes } from './issues';
import { compareMockRoutes, pullMockRoutes } from './pulls';

export function registerIssueAndPullMocks(): void {
  registerMockRoutes([...pullMockRoutes, ...compareMockRoutes, ...issueMockRoutes]);
}
