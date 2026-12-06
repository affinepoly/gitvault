/**
 * Builds the ported repos-rules package's RulesContext (what the Rails payload carried) from REST:
 * branch and tag names, deployment environments and status contexts on the default branch.
 */
import type { Client } from '../../../api/client';
import { branchList, environmentNames, statusContexts, tagList } from '../../../api/settings/rules';
import type { Repo } from '../../../api';
import type { RepoLoc } from '../../../app/paths';
import { ActorBypassMode, type BypassActor } from '../../../legacy/bypass-actors/bypass-actors-types';
import { DEFAULT_HELP_URLS, type RulesContextValue } from '../../../legacy/repos-rules/contexts/RulesContext';
import { REPOSITORY_ROLES } from '../../../api/settings/rules';
import { settingsPaths } from '../paths';

/** Bypass suggestions the legacy `bypass_suggestions` endpoint returned for a repository. */
export function bypassSuggestions(query: string): BypassActor[] {
  const all: BypassActor[] = [
    ...REPOSITORY_ROLES.map((r) => ({
      actorId: r.id,
      actorType: 'RepositoryRole' as const,
      name: r.label,
      _enabled: true,
      _dirty: false,
      bypassMode: ActorBypassMode.ALWAYS,
    })),
    { actorId: null, actorType: 'DeployKey', name: 'Deploy keys', _enabled: true, _dirty: false, bypassMode: ActorBypassMode.ALWAYS },
  ];
  const q = query.trim().toLowerCase();
  return q ? all.filter((a) => (a.name ?? '').toLowerCase().includes(q)) : all;
}

export async function loadRulesEnv(api: Client, loc: RepoLoc, repo: Repo): Promise<RulesContextValue> {
  const defaultBranch = repo.default_branch ?? 'main';
  const [branches, tags, environments, checks] = await Promise.all([
    branchList(api, loc),
    tagList(api, loc),
    environmentNames(api, loc),
    statusContexts(api, loc, defaultBranch),
  ]);
  return {
    repo: { id: repo.id, name: repo.name, ownerLogin: loc.owner, defaultBranch },
    baseAvatarUrl: api.base.replace(/\/api(\/v3)?\/?$/, '') || '',
    helpUrls: DEFAULT_HELP_URLS,
    readOnly: repo.permissions ? !repo.permissions.admin : false,
    rulesetsUrl: settingsPaths.rulesets(loc),
    branches,
    tags,
    getBypassSuggestions: async (q) => bypassSuggestions(q),
    deploymentEnvironments: environments,
    statusCheckSuggestions: checks,
  };
}
