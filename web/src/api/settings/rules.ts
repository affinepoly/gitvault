/**
 * Rules settings client: repository rulesets and classic branch protection, and the mapping between
 * the REST shapes and the legacy repos-rules payload types (web/src/legacy/repos-rules-types).
 *
 * Endpoints (REST shapes as in the Rust gitvault-api-protection crate, views.rs / ruleset.rs):
 *   GET    /repos/{o}/{r}/rulesets?includes_parents=true   list (no conditions/rules)
 *   POST   /repos/{o}/{r}/rulesets                          create
 *   GET    /repos/{o}/{r}/rulesets/{id}                     detail
 *   PUT    /repos/{o}/{r}/rulesets/{id}                     update
 *   DELETE /repos/{o}/{r}/rulesets/{id}
 *   GET    /repos/{o}/{r}/branches?protected=true           protected branches (classic rules)
 *   GET/PUT/DELETE /repos/{o}/{r}/branches/{b}/protection
 *   POST/DELETE    /repos/{o}/{r}/branches/{b}/protection/required_signatures
 * Suggestions for the editor: GET /branches, /tags, /environments, /commits/{ref}/status and
 * /commits/{ref}/check-runs (contexts seen on the default branch head).
 */
import type { Client } from '../client';
import { repoBase, send, seg } from '../http';
import type { BypassActor, BypassActorType } from '../../legacy/bypass-actors/bypass-actors-types';
import { ActorBypassMode } from '../../legacy/bypass-actors/bypass-actors-types';
import type {
  Condition,
  IncludeExcludeParameters,
  Parameter,
  Rule,
  RuleSchema,
  Ruleset,
  RulesetEnforcement,
  RulesetTarget,
} from '../../legacy/repos-rules-types/rules-types';

export interface RepoLocLike {
  owner: string;
  repo: string;
}

const base = (r: RepoLocLike) => repoBase(r.owner, r.repo);

// ---------------------------------------------------------------- REST shapes

export type RestEnforcement = 'active' | 'evaluate' | 'disabled';
export type RestBypassMode = 'always' | 'pull_request' | 'exempt';

export interface RestBypassActor {
  actor_id: number | null;
  actor_type: string;
  bypass_mode?: RestBypassMode;
}

export interface RestRule {
  type: string;
  parameters?: Record<string, unknown>;
}

export interface RestRuleset {
  id: number;
  name: string;
  target?: RulesetTarget;
  source_type?: 'Repository' | 'Organization' | 'Enterprise';
  source?: string;
  enforcement: RestEnforcement;
  conditions?: { ref_name?: { include: string[]; exclude: string[] } } | null;
  rules?: RestRule[];
  bypass_actors?: RestBypassActor[];
  current_user_can_bypass?: string;
  node_id?: string;
  created_at?: string;
  updated_at?: string;
}

export interface RestRulesetBody {
  name: string;
  target: RulesetTarget;
  enforcement: RestEnforcement;
  conditions: { ref_name: { include: string[]; exclude: string[] } };
  rules: RestRule[];
  bypass_actors: RestBypassActor[];
}

// ---------------------------------------------------------------- mapping

const ENFORCEMENT_TO_LEGACY: Record<RestEnforcement, RulesetEnforcement> = { active: 'enabled', evaluate: 'evaluate', disabled: 'disabled' };
const ENFORCEMENT_TO_REST: Record<RulesetEnforcement, RestEnforcement> = { enabled: 'active', evaluate: 'evaluate', disabled: 'disabled' };
export const enforcementToLegacy = (e: string): RulesetEnforcement => ENFORCEMENT_TO_LEGACY[e as RestEnforcement] ?? 'disabled';
export const enforcementToRest = (e: RulesetEnforcement): RestEnforcement => ENFORCEMENT_TO_REST[e];

const MODE_TO_LEGACY: Record<RestBypassMode, ActorBypassMode> = {
  always: ActorBypassMode.ALWAYS,
  pull_request: ActorBypassMode.PRS_ONLY,
  exempt: ActorBypassMode.EXEMPT,
};
export const bypassModeToLegacy = (m: string | undefined): ActorBypassMode => MODE_TO_LEGACY[(m ?? 'always') as RestBypassMode] ?? ActorBypassMode.ALWAYS;
export const bypassModeToRest = (m: ActorBypassMode): RestBypassMode =>
  m === ActorBypassMode.PRS_ONLY ? 'pull_request' : m === ActorBypassMode.EXEMPT ? 'exempt' : 'always';

/** Repository role ids as the server maps them (ruleset.rs `core_role`). */
export const REPOSITORY_ROLES: { id: number; name: string; label: string }[] = [
  { id: 5, name: 'admin', label: 'Repository admin' },
  { id: 2, name: 'maintain', label: 'Maintain' },
  { id: 4, name: 'write', label: 'Write' },
];

/** Display name of a bypass actor; legacy got it from the payload. */
export function bypassActorName(a: RestBypassActor, users: Map<number, string> = new Map()): string | null {
  if (a.actor_type === 'RepositoryRole') return REPOSITORY_ROLES.find((r) => r.id === a.actor_id)?.label ?? `Role ${a.actor_id}`;
  if (a.actor_type === 'DeployKey') return 'Deploy keys';
  if (a.actor_type === 'OrganizationAdmin') return 'Organization admin';
  if (a.actor_type === 'User' && a.actor_id != null) return users.get(a.actor_id) ?? `User ${a.actor_id}`;
  if (a.actor_id != null) return `${a.actor_type} ${a.actor_id}`;
  return a.actor_type;
}

/**
 * REST ruleset -> legacy `Ruleset`. Rules get a synthetic `id` (1-based) so that unchecking a saved
 * rule marks it removed (legacy state keeps db records with `_enabled: false`) instead of dropping it.
 */
export function rulesetToLegacy(r: RestRuleset, users: Map<number, string> = new Map()): Ruleset {
  const target: RulesetTarget = r.target ?? 'branch';
  const conditions: Condition[] = r.conditions?.ref_name
    ? [{ target: 'ref_name', parameters: { include: [...r.conditions.ref_name.include], exclude: [...r.conditions.ref_name.exclude] }, _dirty: false }]
    : [];
  const missing = conditions.length === 0 || (r.conditions?.ref_name?.include.length ?? 0) === 0;
  return {
    id: r.id,
    name: r.name,
    target,
    source: { id: 0, type: r.source_type ?? 'Repository', name: r.source ?? '' },
    enforcement: enforcementToLegacy(r.enforcement),
    conditions,
    rules: (r.rules ?? []).map((rule, i) => ({ id: i + 1, ruleType: rule.type, parameters: { ...(rule.parameters ?? {}) } })) as unknown as Rule[],
    bypassActors: (r.bypass_actors ?? []).map((a, i) => ({
      id: i + 1,
      actorId: a.actor_id,
      actorType: a.actor_type as BypassActorType,
      name: bypassActorName(a, users),
      _enabled: true,
      _dirty: false,
      bypassMode: bypassModeToLegacy(a.bypass_mode),
    })),
    missingConditionTargets: missing && r.conditions !== undefined ? ['ref'] : [],
  };
}

/**
 * Fill parameters the server requires but the form may leave unset (legacy's Rails controller did
 * the same): booleans -> false, integers -> the range minimum (or the schema default), arrays -> [].
 */
export function withRequiredDefaults(parameters: Parameter, schema: RuleSchema | undefined): Parameter {
  if (!schema) return parameters;
  const out: Parameter = { ...parameters };
  for (const f of schema.parameterSchema.fields) {
    if (out[f.name] !== undefined && !(typeof out[f.name] === 'number' && Number.isNaN(out[f.name]))) continue;
    if (f.default_value !== undefined) out[f.name] = f.default_value as Parameter[string];
    else if (!f.required) continue;
    else if (f.type === 'boolean') out[f.name] = false;
    else if (f.type === 'integer') out[f.name] = Number((f.allowed_range ?? '0').split('..')[0]) || 0;
    else if (f.type === 'array') out[f.name] = [];
  }
  return out;
}

/** Legacy form state -> REST body. Disabled rules and bypass actors are dropped. */
export function rulesetToRest(r: Pick<Ruleset, 'name' | 'target' | 'enforcement' | 'conditions' | 'rules' | 'bypassActors'>, schemas: RuleSchema[] = []): RestRulesetBody {
  const ref = r.conditions.find((c) => c.target === 'ref_name')?.parameters as IncludeExcludeParameters | undefined;
  const bySchema = new Map(schemas.map((s) => [s.type, s]));
  return {
    name: r.name.trim(),
    target: r.target,
    enforcement: enforcementToRest(r.enforcement),
    conditions: { ref_name: { include: ref?.include ?? [], exclude: ref?.exclude ?? [] } },
    rules: r.rules
      .filter((rule) => rule._enabled !== false)
      .map((rule) => {
        const params = withRequiredDefaults((rule.parameters ?? {}) as Parameter, bySchema.get(rule.ruleType));
        return Object.keys(params).length ? { type: rule.ruleType, parameters: params as Record<string, unknown> } : { type: rule.ruleType };
      }),
    bypass_actors: (r.bypassActors ?? [])
      .filter((a: BypassActor) => a._enabled !== false)
      .map((a: BypassActor) => ({
        actor_id: a.actorId === null || a.actorId === undefined ? null : Number(a.actorId),
        actor_type: a.actorType,
        bypass_mode: bypassModeToRest(a.bypassMode),
      })),
  };
}

/**
 * A REST 422 (`{message, errors: [...]}`) -> the legacy DetailedValidationErrors shape, so the
 * editor can show messages inline: `name` errors under general, rule errors by rule type.
 */
export function validationDetails(message: string, errors: unknown) {
  const general: Record<string, { error_code: string; message: string; field?: string }[]> = {};
  const rules: Record<string, { error_code: string; message: string; field?: string }[]> = {};
  const conditions: Record<string, { error_code: string; message: string }[]> = {};
  for (const e of Array.isArray(errors) ? errors : []) {
    const text = typeof e === 'string' ? e : String((e as { message?: string }).message ?? message);
    const m = /^rules?(?:\[\d+\])?\.?\s*(\w+)?/.exec(text);
    if (/name/i.test(text) && !/rule/i.test(text)) (general.name ??= []).push({ error_code: 'invalid', message: text });
    else if (/ref_name|condition/i.test(text)) (conditions.ref ??= []).push({ error_code: 'invalid', message: text });
    else if (m?.[1]) (rules[m[1]] ??= []).push({ error_code: 'invalid', message: text });
  }
  return { message, general, rules, conditions, bypass_actors: {} };
}

// ---------------------------------------------------------------- rulesets

export const listRulesets = (api: Client, r: RepoLocLike, target?: RulesetTarget) =>
  api.get<RestRuleset[]>(`${base(r)}/rulesets?includes_parents=true&per_page=100${target ? `&targets=${target}` : ''}`);
export const getRuleset = (api: Client, r: RepoLocLike, id: number) => api.get<RestRuleset>(`${base(r)}/rulesets/${id}`);
export const createRuleset = (api: Client, r: RepoLocLike, body: RestRulesetBody) => send<RestRuleset>(api, 'POST', `${base(r)}/rulesets`, body);
export const updateRuleset = (api: Client, r: RepoLocLike, id: number, body: RestRulesetBody) => send<RestRuleset>(api, 'PUT', `${base(r)}/rulesets/${id}`, body);
export const deleteRuleset = (api: Client, r: RepoLocLike, id: number) => send(api, 'DELETE', `${base(r)}/rulesets/${id}`);

/** The list endpoint omits conditions and rules; fetch each ruleset for the list's counts. */
export async function listRulesetsDetailed(api: Client, r: RepoLocLike): Promise<RestRuleset[]> {
  const list = await listRulesets(api, r);
  return Promise.all(list.map(async (x) => ({ ...x, ...(await getRuleset(api, r, x.id).catch(() => ({}))) })));
}

// ---------------------------------------------------------------- editor suggestions

const names = async (api: Client, path: string): Promise<string[]> =>
  (await api.get<{ name: string }[]>(path).catch(() => [] as { name: string }[])).map((b) => b.name);

export const branchList = (api: Client, r: RepoLocLike) => names(api, `${base(r)}/branches?per_page=100`);
export const tagList = (api: Client, r: RepoLocLike) => names(api, `${base(r)}/tags?per_page=100`);

export async function environmentNames(api: Client, r: RepoLocLike): Promise<string[]> {
  const res = await api.get<{ environments?: { name: string }[] }>(`${base(r)}/environments?per_page=100`).catch(() => ({ environments: [] }));
  return (res.environments ?? []).map((e) => e.name);
}

/** Status contexts and check run names on a ref (status check suggestions). */
export async function statusContexts(api: Client, r: RepoLocLike, ref: string): Promise<string[]> {
  const [status, runs] = await Promise.all([
    api.get<{ statuses?: { context: string }[] }>(`${base(r)}/commits/${seg(ref)}/status`).catch(() => ({ statuses: [] })),
    api.get<{ check_runs?: { name: string }[] }>(`${base(r)}/commits/${seg(ref)}/check-runs?per_page=100`).catch(() => ({ check_runs: [] })),
  ]);
  return [...new Set([...(status.statuses ?? []).map((s) => s.context), ...(runs.check_runs ?? []).map((c) => c.name)])].sort();
}

// ---------------------------------------------------------------- classic branch protection

export interface ProtectedBranchSummary {
  name: string;
  protected: boolean;
}

export const protectedBranches = (api: Client, r: RepoLocLike) =>
  api.get<ProtectedBranchSummary[]>(`${base(r)}/branches?protected=true&per_page=100`);

type Enabled = { enabled: boolean };

/** GET /branches/{b}/protection (views.rs `BranchProtectionView`). */
export interface BranchProtection {
  url?: string;
  required_status_checks?: { strict: boolean; contexts: string[]; checks?: { context: string; app_id: number | null }[] } | null;
  required_pull_request_reviews?: {
    dismiss_stale_reviews: boolean;
    require_code_owner_reviews: boolean;
    require_last_push_approval?: boolean;
    required_approving_review_count: number;
  } | null;
  required_signatures?: Enabled;
  enforce_admins?: Enabled;
  required_linear_history?: Enabled;
  allow_force_pushes?: Enabled;
  allow_deletions?: Enabled;
  block_creations?: Enabled;
  required_conversation_resolution?: Enabled;
  lock_branch?: Enabled;
  allow_fork_syncing?: Enabled;
  restrictions?: { users: { login: string }[]; teams: { slug: string }[]; apps: { slug: string }[] } | null;
}

/** The editor's form state, one field per legacy checkbox (branch_protection_rules/_form.html.erb). */
export interface BranchProtectionForm {
  pattern: string;
  requirePullRequest: boolean;
  requireApprovals: boolean;
  approvals: number;
  dismissStale: boolean;
  codeOwners: boolean;
  lastPushApproval: boolean;
  requireStatusChecks: boolean;
  strict: boolean;
  contexts: string[];
  conversationResolution: boolean;
  signedCommits: boolean;
  linearHistory: boolean;
  lockBranch: boolean;
  allowForkSyncing: boolean;
  enforceAdmins: boolean;
  allowForcePushes: boolean;
  allowDeletions: boolean;
}

export const emptyProtectionForm = (pattern = ''): BranchProtectionForm => ({
  pattern,
  requirePullRequest: false,
  requireApprovals: true,
  approvals: 1,
  dismissStale: false,
  codeOwners: false,
  lastPushApproval: false,
  requireStatusChecks: false,
  strict: false,
  contexts: [],
  conversationResolution: false,
  signedCommits: false,
  linearHistory: false,
  lockBranch: false,
  allowForkSyncing: false,
  enforceAdmins: false,
  allowForcePushes: false,
  allowDeletions: false,
});

export function protectionToForm(pattern: string, p: BranchProtection): BranchProtectionForm {
  const pr = p.required_pull_request_reviews;
  const sc = p.required_status_checks;
  return {
    pattern,
    requirePullRequest: !!pr,
    requireApprovals: pr ? pr.required_approving_review_count > 0 : true,
    approvals: pr && pr.required_approving_review_count > 0 ? pr.required_approving_review_count : 1,
    dismissStale: !!pr?.dismiss_stale_reviews,
    codeOwners: !!pr?.require_code_owner_reviews,
    lastPushApproval: !!pr?.require_last_push_approval,
    requireStatusChecks: !!sc,
    strict: !!sc?.strict,
    contexts: sc ? [...new Set([...(sc.contexts ?? []), ...(sc.checks ?? []).map((c) => c.context)])] : [],
    conversationResolution: !!p.required_conversation_resolution?.enabled,
    signedCommits: !!p.required_signatures?.enabled,
    linearHistory: !!p.required_linear_history?.enabled,
    lockBranch: !!p.lock_branch?.enabled,
    allowForkSyncing: !!p.allow_fork_syncing?.enabled,
    enforceAdmins: !!p.enforce_admins?.enabled,
    allowForcePushes: !!p.allow_force_pushes?.enabled,
    allowDeletions: !!p.allow_deletions?.enabled,
  };
}

/** Form -> PUT /branches/{b}/protection body (all four required keys present, null when off). */
export function formToProtectionBody(f: BranchProtectionForm) {
  return {
    required_status_checks: f.requireStatusChecks ? { strict: f.strict, checks: f.contexts.map((context) => ({ context })) } : null,
    enforce_admins: f.enforceAdmins,
    required_pull_request_reviews: f.requirePullRequest
      ? {
          dismiss_stale_reviews: f.dismissStale,
          require_code_owner_reviews: f.codeOwners,
          require_last_push_approval: f.lastPushApproval,
          required_approving_review_count: f.requireApprovals ? f.approvals : 0,
        }
      : null,
    restrictions: null,
    required_linear_history: f.linearHistory,
    allow_force_pushes: f.allowForcePushes,
    allow_deletions: f.allowDeletions,
    required_conversation_resolution: f.conversationResolution,
    lock_branch: f.lockBranch,
    allow_fork_syncing: f.lockBranch && f.allowForkSyncing,
  };
}

const protectionPath = (r: RepoLocLike, branch: string) => `${base(r)}/branches/${seg(branch)}/protection`;

export const getProtection = (api: Client, r: RepoLocLike, branch: string) => api.get<BranchProtection>(protectionPath(r, branch));
export const deleteProtection = (api: Client, r: RepoLocLike, branch: string) => send(api, 'DELETE', protectionPath(r, branch));

/** PUT the protection, then turn signed commits on/off through their own endpoint (as the API needs). */
export async function saveProtection(api: Client, r: RepoLocLike, f: BranchProtectionForm, previous?: BranchProtectionForm): Promise<void> {
  await send(api, 'PUT', protectionPath(r, f.pattern), formToProtectionBody(f));
  if (f.signedCommits !== (previous?.signedCommits ?? false)) {
    await send(api, f.signedCommits ? 'POST' : 'DELETE', `${protectionPath(r, f.pattern)}/required_signatures`);
  }
}

// ---------------------------------------------------------------- pattern rules as rulesets

/**
 * A branch name pattern (fnmatch: `*`, `?`, `[…]`) rather than a branch name. Legacy stored such
 * a pattern on the classic rule itself (ProtectedBranch#name, branch_protection_rules_controller);
 * the REST classic protection endpoint takes a branch name only (404 "Branch not found" for a
 * pattern), so a pattern rule is saved as the equivalent repository ruleset instead.
 */
export const isBranchPattern = (name: string) => /[*?[]/.test(name);

/** The classic form as a branch ruleset named after the pattern (as legacy's "Convert to ruleset"). */
export function formToPatternRuleset(f: BranchProtectionForm): RestRulesetBody {
  const pattern = f.pattern.trim();
  const rules: RestRule[] = [];
  if (!f.allowDeletions) rules.push({ type: 'deletion' });
  if (!f.allowForcePushes) rules.push({ type: 'non_fast_forward' });
  if (f.linearHistory) rules.push({ type: 'required_linear_history' });
  if (f.signedCommits) rules.push({ type: 'required_signatures' });
  if (f.lockBranch) rules.push({ type: 'update' });
  if (f.requirePullRequest || f.conversationResolution) {
    rules.push({
      type: 'pull_request',
      parameters: {
        required_approving_review_count: f.requirePullRequest && f.requireApprovals ? f.approvals : 0,
        dismiss_stale_reviews_on_push: f.requirePullRequest && f.dismissStale,
        require_code_owner_review: f.requirePullRequest && f.codeOwners,
        require_last_push_approval: f.requirePullRequest && f.lastPushApproval,
        required_review_thread_resolution: f.conversationResolution,
      },
    });
  }
  if (f.requireStatusChecks) {
    rules.push({
      type: 'required_status_checks',
      parameters: { strict_required_status_checks_policy: f.strict, required_status_checks: f.contexts.map((context) => ({ context })) },
    });
  }
  return {
    name: pattern,
    target: 'branch',
    enforcement: 'active',
    conditions: { ref_name: { include: [`refs/heads/${pattern}`], exclude: [] } },
    rules,
    // Classic rules do not bind administrators unless "Do not allow bypassing" is checked.
    bypass_actors: f.enforceAdmins ? [] : [{ actor_id: 5, actor_type: 'RepositoryRole', bypass_mode: 'always' }],
  };
}

/** This repository's branch rulesets named with a pattern: the pattern rules of the Branches list. */
export function patternRulesets(rulesets: RestRuleset[]): { id: number; pattern: string }[] {
  return rulesets
    .filter((r) => (r.target ?? 'branch') === 'branch' && (r.source_type ?? 'Repository') === 'Repository' && isBranchPattern(r.name))
    .map((r) => ({ id: r.id, pattern: r.name }));
}
