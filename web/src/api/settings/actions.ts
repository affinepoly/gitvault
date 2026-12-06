/**
 * Repository settings client: Actions secrets and variables, environments, deployment branch
 * policies, environment secrets and variables.
 *
 * Endpoints (shapes from crates/api/gitvault-api-actions/src/secrets.rs and the legacy REST
 * description in /work/decoded/app/api/description):
 *   GET    /repos/{o}/{r}/actions/secrets                 {total_count, secrets: [{name, created_at, updated_at}]}
 *   GET    /repos/{o}/{r}/actions/secrets/public-key      {key_id, key}
 *   PUT    /repos/{o}/{r}/actions/secrets/{name}          {encrypted_value, key_id} (sealed box)
 *   DELETE /repos/{o}/{r}/actions/secrets/{name}
 *   GET    /repos/{o}/{r}/actions/variables               {total_count, variables: [{name, value, created_at, updated_at}]}
 *   POST   /repos/{o}/{r}/actions/variables               {name, value}
 *   PATCH  /repos/{o}/{r}/actions/variables/{name}        {name?, value?}
 *   DELETE /repos/{o}/{r}/actions/variables/{name}
 *   GET    /repos/{o}/{r}/environments                    {total_count, environments: [...]}
 *   GET/PUT/DELETE /repos/{o}/{r}/environments/{env}
 *   GET/POST /repos/{o}/{r}/environments/{env}/deployment-branch-policies, DELETE .../{id}
 *   and the secrets/variables endpoints above under /environments/{env}/.
 * Secret values are write-only: no response carries one, and nothing here reads one.
 */
import { encryptToBase64 } from '../../legacy/encryption/encrypt';
import type { Client } from '../client';
import { repoBase, send, seg } from '../http';
import type { User } from '../types';

export interface RepoLocLike {
  owner: string;
  repo: string;
}

export interface ActionsSecret {
  name: string;
  created_at: string;
  updated_at: string;
}

export interface ActionsVariable {
  name: string;
  value: string;
  created_at: string;
  updated_at: string;
}

export interface PublicKey {
  key_id: string;
  key: string;
}

/** `/actions` for repository credentials, `/environments/{env}` for environment ones. */
const scopeBase = (r: RepoLocLike, env?: string) => `${repoBase(r.owner, r.repo)}${env ? `/environments/${seg(env)}` : '/actions'}`;

export async function listSecrets(api: Client, r: RepoLocLike, env?: string): Promise<ActionsSecret[]> {
  return (await api.get<{ secrets: ActionsSecret[] }>(`${scopeBase(r, env)}/secrets?per_page=100`)).secrets ?? [];
}

export const secretsPublicKey = (api: Client, r: RepoLocLike, env?: string) => api.get<PublicKey>(`${scopeBase(r, env)}/secrets/public-key`);

/** Encrypt `value` with the scope's public key (crypto_box_seal) and store it. */
export async function putSecret(api: Client, r: RepoLocLike, name: string, value: string, env?: string, key?: PublicKey): Promise<void> {
  const pk = key ?? (await secretsPublicKey(api, r, env));
  const encrypted_value = await encryptToBase64(value, pk.key);
  await send(api, 'PUT', `${scopeBase(r, env)}/secrets/${seg(name)}`, { encrypted_value, key_id: pk.key_id });
}

export const deleteSecret = (api: Client, r: RepoLocLike, name: string, env?: string) => send(api, 'DELETE', `${scopeBase(r, env)}/secrets/${seg(name)}`);

export async function listVariables(api: Client, r: RepoLocLike, env?: string): Promise<ActionsVariable[]> {
  return (await api.get<{ variables: ActionsVariable[] }>(`${scopeBase(r, env)}/variables?per_page=30`)).variables ?? [];
}

export const getVariable = (api: Client, r: RepoLocLike, name: string, env?: string) => api.get<ActionsVariable>(`${scopeBase(r, env)}/variables/${seg(name)}`);

export const createVariable = (api: Client, r: RepoLocLike, name: string, value: string, env?: string) =>
  send(api, 'POST', `${scopeBase(r, env)}/variables`, { name, value });

export const updateVariable = (api: Client, r: RepoLocLike, name: string, body: { name?: string; value?: string }, env?: string) =>
  send(api, 'PATCH', `${scopeBase(r, env)}/variables/${seg(name)}`, body);

export const deleteVariable = (api: Client, r: RepoLocLike, name: string, env?: string) => send(api, 'DELETE', `${scopeBase(r, env)}/variables/${seg(name)}`);

/**
 * Name rules from the legacy variables form (variables/new_variable.html.erb and the Kredz
 * validation): alphanumerics or underscores, not starting with a digit or `GITVAULT_`.
 * Secrets follow the same rules. Returns an error message, or null when valid.
 */
export function credentialNameError(name: string, kind: 'secret' | 'variable'): string | null {
  const Kind = kind === 'secret' ? 'Secret' : 'Variable';
  if (!name) return `${Kind} name is required`;
  if (!/^[A-Za-z0-9_]+$/.test(name)) return `${Kind} names can only contain alphanumeric characters ([a-z], [A-Z], [0-9]) or underscores (_). Spaces are not allowed.`;
  if (/^[0-9]/.test(name)) return `${Kind} names cannot start with a number.`;
  if (/^GITVAULT_/i.test(name)) return `${Kind} names cannot start with GITVAULT_ prefix.`;
  return null;
}

// ---------------------------------------------------------------- environments

export interface Reviewer {
  type: 'User' | 'Team';
  reviewer: (User & { slug?: string; name?: string | null }) | null;
}

export type ProtectionRule =
  | { id: number; type: 'wait_timer'; wait_timer: number }
  | { id: number; type: 'required_reviewers'; prevent_self_review?: boolean; reviewers: Reviewer[] }
  | { id: number; type: 'branch_policy' };

export interface Environment {
  id: number;
  name: string;
  url?: string;
  html_url?: string;
  created_at: string;
  updated_at: string;
  can_admins_bypass?: boolean;
  protection_rules?: ProtectionRule[];
  deployment_branch_policy: { protected_branches: boolean; custom_branch_policies: boolean } | null;
}

export interface EnvironmentUpdate {
  wait_timer?: number;
  prevent_self_review?: boolean;
  reviewers?: { type: 'User' | 'Team'; id: number }[] | null;
  deployment_branch_policy?: { protected_branches: boolean; custom_branch_policies: boolean } | null;
  can_admins_bypass?: boolean;
}

export interface BranchPolicy {
  id: number;
  name: string;
  type?: 'branch' | 'tag';
}

const envBase = (r: RepoLocLike) => `${repoBase(r.owner, r.repo)}/environments`;

export async function listEnvironments(api: Client, r: RepoLocLike): Promise<Environment[]> {
  return (await api.get<{ environments: Environment[] }>(`${envBase(r)}?per_page=100`)).environments ?? [];
}

export const getEnvironment = (api: Client, r: RepoLocLike, name: string) => api.get<Environment>(`${envBase(r)}/${seg(name)}`);
export const putEnvironment = (api: Client, r: RepoLocLike, name: string, body: EnvironmentUpdate = {}) => send<Environment>(api, 'PUT', `${envBase(r)}/${seg(name)}`, body);
export const deleteEnvironment = (api: Client, r: RepoLocLike, name: string) => send(api, 'DELETE', `${envBase(r)}/${seg(name)}`);

export async function listBranchPolicies(api: Client, r: RepoLocLike, env: string): Promise<BranchPolicy[]> {
  return (await api.get<{ branch_policies: BranchPolicy[] }>(`${envBase(r)}/${seg(env)}/deployment-branch-policies?per_page=100`)).branch_policies ?? [];
}

export const createBranchPolicy = (api: Client, r: RepoLocLike, env: string, body: { name: string; type: 'branch' | 'tag' }) =>
  send<BranchPolicy>(api, 'POST', `${envBase(r)}/${seg(env)}/deployment-branch-policies`, body);
export const updateBranchPolicy = (api: Client, r: RepoLocLike, env: string, id: number, name: string) =>
  send<BranchPolicy>(api, 'PUT', `${envBase(r)}/${seg(env)}/deployment-branch-policies/${id}`, { name });
export const deleteBranchPolicy = (api: Client, r: RepoLocLike, env: string, id: number) => send(api, 'DELETE', `${envBase(r)}/${seg(env)}/deployment-branch-policies/${id}`);

/** Which of the three legacy branch-policy menu entries a policy object corresponds to. */
export type BranchPolicyKind = 'all-branches' | 'protected-branches' | 'selected-branches-and-tags';

export function branchPolicyKind(p: Environment['deployment_branch_policy']): BranchPolicyKind {
  if (!p) return 'all-branches';
  if (p.protected_branches) return 'protected-branches';
  if (p.custom_branch_policies) return 'selected-branches-and-tags';
  return 'all-branches';
}

export function branchPolicyFor(kind: BranchPolicyKind): Environment['deployment_branch_policy'] {
  if (kind === 'protected-branches') return { protected_branches: true, custom_branch_policies: false };
  if (kind === 'selected-branches-and-tags') return { protected_branches: false, custom_branch_policies: true };
  return null;
}

/**
 * Refs matched by a deployment policy name pattern (File::fnmatch semantics as in legacy:
 * `*` does not cross `/`, `**` does, `?` is one character, `[...]` a class).
 */
export function matchesPattern(pattern: string, ref: string): boolean {
  let re = '';
  for (let i = 0; i < pattern.length; i++) {
    const c = pattern[i] ?? '';
    if (c === '*') {
      if (pattern[i + 1] === '*') {
        re += '.*';
        i++;
      } else re += '[^/]*';
    } else if (c === '?') re += '[^/]';
    else if (c === '[') {
      const end = pattern.indexOf(']', i + 1);
      if (end < 0) re += '\\[';
      else {
        re += `[${pattern.slice(i + 1, end).replace(/\\/g, '\\\\')}]`;
        i = end;
      }
    } else re += c.replace(/[.+^${}()|\\]/g, '\\$&');
  }
  return new RegExp(`^${re}$`).test(ref);
}
