import type { RouteObject } from 'react-router-dom';
import { SettingsPlaceholder } from '../components';

/** Settings routes for rules (relative to `/{owner}/{repo}/settings`). */
export const rulesRoutes: RouteObject[] = [
  { path: 'rules/*', element: <SettingsPlaceholder title="Rulesets" /> },
  { path: 'branches', element: <SettingsPlaceholder title="Branches" /> },
  { path: 'branch_protection_rules/*', element: <SettingsPlaceholder title="Branch protection rule" /> },
  { path: 'tag_protection', element: <SettingsPlaceholder title="Tags" /> },
];
