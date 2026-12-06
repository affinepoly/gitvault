/**
 * Repository settings URLs, as in the legacy Rails routes (`config/routes.rb` in /work/decoded):
 *
 *   /{owner}/{repo}/settings                         General (edit_repository_path)
 *   /settings/access                                 Collaborators and teams (repository_access_management_path)
 *   /settings/rules[/new|/{id}]                      Rulesets (repos-rules package routes)
 *   /settings/branches, /settings/branch_protection_rules/{new|id}
 *   /settings/tag_protection
 *   /settings/hooks[/new|/{id}]                      Webhooks (hooks_path)
 *   /settings/keys[/new]                             Deploy keys
 *   /settings/secrets/actions[/new|/{name}]          Actions secrets
 *   /settings/variables/actions[/new|/{name}]        Actions variables
 *   /settings/environments[/new|/{id}/edit]
 *   /settings/pages
 *   /settings/key_links                              Autolink references
 *   /settings/notifications                          Email notifications
 */
import { repoPath, type RepoLoc } from '../../app/paths';

const seg = encodeURIComponent;

export const settingsPath = (r: RepoLoc, sub = ''): string => `${repoPath(r)}/settings${sub ? `/${sub}` : ''}`;

export const settingsPaths = {
  general: (r: RepoLoc) => settingsPath(r),
  access: (r: RepoLoc) => settingsPath(r, 'access'),
  rulesets: (r: RepoLoc) => settingsPath(r, 'rules'),
  newRuleset: (r: RepoLoc, target: 'branch' | 'tag' = 'branch') => `${settingsPath(r, 'rules/new')}?target=${target}`,
  ruleset: (r: RepoLoc, id: number | string) => settingsPath(r, `rules/${seg(String(id))}`),
  branches: (r: RepoLoc) => settingsPath(r, 'branches'),
  newBranchProtection: (r: RepoLoc) => settingsPath(r, 'branch_protection_rules/new'),
  branchProtection: (r: RepoLoc, pattern: string) => settingsPath(r, `branch_protection_rules/${seg(pattern)}`),
  tags: (r: RepoLoc) => settingsPath(r, 'tag_protection'),
  hooks: (r: RepoLoc) => settingsPath(r, 'hooks'),
  newHook: (r: RepoLoc) => settingsPath(r, 'hooks/new'),
  hook: (r: RepoLoc, id: number | string, tab?: 'deliveries') => settingsPath(r, `hooks/${seg(String(id))}${tab ? `/${tab}` : ''}`),
  keys: (r: RepoLoc) => settingsPath(r, 'keys'),
  newKey: (r: RepoLoc) => settingsPath(r, 'keys/new'),
  secrets: (r: RepoLoc) => settingsPath(r, 'secrets/actions'),
  newSecret: (r: RepoLoc) => settingsPath(r, 'secrets/actions/new'),
  secret: (r: RepoLoc, name: string) => settingsPath(r, `secrets/actions/${seg(name)}`),
  variables: (r: RepoLoc) => settingsPath(r, 'variables/actions'),
  newVariable: (r: RepoLoc) => settingsPath(r, 'variables/actions/new'),
  variable: (r: RepoLoc, name: string) => settingsPath(r, `variables/actions/${seg(name)}`),
  environments: (r: RepoLoc) => settingsPath(r, 'environments'),
  newEnvironment: (r: RepoLoc) => settingsPath(r, 'environments/new'),
  environment: (r: RepoLoc, name: string) => settingsPath(r, `environments/${seg(name)}/edit`),
  pages: (r: RepoLoc) => settingsPath(r, 'pages'),
  autolinks: (r: RepoLoc) => settingsPath(r, 'key_links'),
  notifications: (r: RepoLoc) => settingsPath(r, 'notifications'),
  actions: (r: RepoLoc) => settingsPath(r, 'actions'),
  runners: (r: RepoLoc) => settingsPath(r, 'actions/runners'),
  securityAnalysis: (r: RepoLoc) => settingsPath(r, 'security_analysis'),
  installations: (r: RepoLoc) => settingsPath(r, 'installations'),
};
