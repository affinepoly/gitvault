import type { RouteObject } from 'react-router-dom';
import { lazyPages } from '../../../components/lazy';

const page = lazyPages(() => import('../settings-pages'));
const BranchesPage = page('BranchesPage');
const BranchProtectionPage = page('BranchProtectionPage');
const RulesetEditPage = page('RulesetEditPage');
const RulesetsPage = page('RulesetsPage');
const TagsPage = page('TagsPage');

/**
 * Settings routes for rules (relative to `/{owner}/{repo}/settings`). `rules/:id` also serves
 * `rules/new`, so that after "Create" the ported editor (which navigates to `../{id}`) stays mounted.
 */
export const rulesRoutes: RouteObject[] = [
  { path: 'rules', element: <RulesetsPage /> },
  { path: 'rules/:id', element: <RulesetEditPage /> },
  { path: 'branches', element: <BranchesPage /> },
  { path: 'branch_protection_rules/new', element: <BranchProtectionPage /> },
  { path: 'branch_protection_rules/:pattern', element: <BranchProtectionPage /> },
  { path: 'tag_protection', element: <TagsPage /> },
];
