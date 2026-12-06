/**
 * Repository settings client: General (repository update, transfer, delete), collaborators,
 * invitations, teams and email notification (push email) settings.
 *
 * Endpoints (REST shapes as in /work/decoded/app/api and the Rust gitvault-api crates):
 *   PATCH  /repos/{o}/{r}                                served (gitvault-api repos/mod.rs)
 *   DELETE /repos/{o}/{r}                                served
 *   POST   /repos/{o}/{r}/transfer                       gitvault-api-repo-admin (not mounted yet)
 *   GET    /repos/{o}/{r}/collaborators?affiliation=direct
 *   PUT    /repos/{o}/{r}/collaborators/{u}  {permission}
 *   DELETE /repos/{o}/{r}/collaborators/{u}
 *   GET    /repos/{o}/{r}/invitations, PATCH/DELETE /invitations/{id}
 *   GET    /repos/{o}/{r}/teams, PUT/DELETE /orgs/{org}/teams/{slug}/repos/{o}/{r}
 *   GET/PUT /repos/{o}/{r}/notifications/email           push emails (Rails-only in legacy; mocked)
 */
import type { Client } from '../client';
import { repoBase, send, seg } from '../http';
import type { Repo, User } from '../types';

export interface RepoLocLike {
  owner: string;
  repo: string;
}

const base = (r: RepoLocLike) => repoBase(r.owner, r.repo);

/** Fields of the repository the settings pages read (superset of `Repo`). */
export interface RepoSettings extends Repo {
  allow_merge_commit?: boolean;
  allow_squash_merge?: boolean;
  allow_rebase_merge?: boolean;
  allow_auto_merge?: boolean;
  allow_update_branch?: boolean;
  delete_branch_on_merge?: boolean;
  allow_forking?: boolean;
  web_commit_signoff_required?: boolean;
  squash_merge_commit_title?: 'PR_TITLE' | 'COMMIT_OR_PR_TITLE';
  squash_merge_commit_message?: 'PR_BODY' | 'COMMIT_MESSAGES' | 'BLANK';
  merge_commit_title?: 'PR_TITLE' | 'MERGE_MESSAGE';
  merge_commit_message?: 'PR_BODY' | 'PR_TITLE' | 'BLANK';
  has_pages?: boolean;
  has_downloads?: boolean;
  has_pull_requests?: boolean;
  disabled?: boolean;
}

export type RepoUpdate = Partial<{
  name: string;
  description: string | null;
  homepage: string | null;
  private: boolean;
  visibility: 'public' | 'private' | 'internal';
  has_issues: boolean;
  has_projects: boolean;
  has_wiki: boolean;
  has_discussions: boolean;
  is_template: boolean;
  default_branch: string;
  allow_squash_merge: boolean;
  allow_merge_commit: boolean;
  allow_rebase_merge: boolean;
  allow_auto_merge: boolean;
  delete_branch_on_merge: boolean;
  allow_update_branch: boolean;
  allow_forking: boolean;
  archived: boolean;
  web_commit_signoff_required: boolean;
  squash_merge_commit_title: RepoSettings['squash_merge_commit_title'];
  squash_merge_commit_message: RepoSettings['squash_merge_commit_message'];
  merge_commit_title: RepoSettings['merge_commit_title'];
  merge_commit_message: RepoSettings['merge_commit_message'];
}>;

export const repoSettings = (api: Client, r: RepoLocLike) => api.get<RepoSettings>(base(r));
export const updateRepo = (api: Client, r: RepoLocLike, body: RepoUpdate) => send<RepoSettings>(api, 'PATCH', base(r), body);
export const deleteRepo = (api: Client, r: RepoLocLike) => send(api, 'DELETE', base(r));
export const transferRepo = (api: Client, r: RepoLocLike, body: { new_owner: string; new_name?: string }) =>
  send<RepoSettings>(api, 'POST', `${base(r)}/transfer`, body);

/** Branch names for the default branch picker (first 100). */
export const branchNames = async (api: Client, r: RepoLocLike): Promise<string[]> =>
  (await api.get<{ name: string }[]>(`${base(r)}/branches?per_page=100`)).map((b) => b.name);

// Collaborators and teams

export type RepoRole = 'pull' | 'triage' | 'push' | 'maintain' | 'admin';
/** Role names as the legacy access page shows them. */
export const ROLE_LABELS: Record<RepoRole, string> = { pull: 'Read', triage: 'Triage', push: 'Write', maintain: 'Maintain', admin: 'Admin' };

export interface Collaborator extends User {
  type?: string;
  permissions?: { admin: boolean; maintain?: boolean; push: boolean; triage?: boolean; pull: boolean };
  role_name?: string;
}

export interface Invitation {
  id: number;
  invitee: User | null;
  inviter: User | null;
  permissions: 'read' | 'triage' | 'write' | 'maintain' | 'admin';
  created_at: string;
  expired?: boolean;
}

export interface RepoTeam {
  id: number;
  name: string;
  slug: string;
  description?: string | null;
  permission: string;
  members_count?: number;
  organization?: { login: string };
}

/** The role of a collaborator: `role_name` when present, else the highest permission flag. */
export function collaboratorRole(c: Pick<Collaborator, 'role_name' | 'permissions'>): RepoRole {
  const byName: Record<string, RepoRole> = { read: 'pull', pull: 'pull', triage: 'triage', write: 'push', push: 'push', maintain: 'maintain', admin: 'admin' };
  const named = c.role_name ? byName[c.role_name.toLowerCase()] : undefined;
  if (named) return named;
  const p = c.permissions;
  if (!p) return 'pull';
  if (p.admin) return 'admin';
  if (p.maintain) return 'maintain';
  if (p.push) return 'push';
  if (p.triage) return 'triage';
  return 'pull';
}

/** Invitation permissions use read/write names; map them to roles. */
export const invitationRole = (p: Invitation['permissions']): RepoRole =>
  ({ read: 'pull', triage: 'triage', write: 'push', maintain: 'maintain', admin: 'admin' } as const)[p] ?? 'pull';

export const collaborators = (api: Client, r: RepoLocLike) => api.get<Collaborator[]>(`${base(r)}/collaborators?affiliation=direct&per_page=100`);
export const invitations = (api: Client, r: RepoLocLike) => api.get<Invitation[]>(`${base(r)}/invitations?per_page=100`);
export const repoTeams = (api: Client, r: RepoLocLike) => api.get<RepoTeam[]>(`${base(r)}/teams?per_page=100`);
export const addCollaborator = (api: Client, r: RepoLocLike, login: string, permission: RepoRole) =>
  send<Invitation | undefined>(api, 'PUT', `${base(r)}/collaborators/${seg(login)}`, { permission });
export const removeCollaborator = (api: Client, r: RepoLocLike, login: string) => send(api, 'DELETE', `${base(r)}/collaborators/${seg(login)}`);
export const updateInvitation = (api: Client, r: RepoLocLike, id: number, permissions: Invitation['permissions']) =>
  send<Invitation>(api, 'PATCH', `${base(r)}/invitations/${id}`, { permissions });
export const deleteInvitation = (api: Client, r: RepoLocLike, id: number) => send(api, 'DELETE', `${base(r)}/invitations/${id}`);
export const setTeamAccess = (api: Client, r: RepoLocLike, org: string, slug: string, permission: RepoRole) =>
  send(api, 'PUT', `/orgs/${seg(org)}/teams/${seg(slug)}/repos/${seg(r.owner)}/${seg(r.repo)}`, { permission });
export const removeTeam = (api: Client, r: RepoLocLike, org: string, slug: string) =>
  send(api, 'DELETE', `/orgs/${seg(org)}/teams/${seg(slug)}/repos/${seg(r.owner)}/${seg(r.repo)}`);
/** User suggestions for the add-people dialog (`/search/users`). */
export const searchUsers = async (api: Client, q: string): Promise<User[]> =>
  (await api.get<{ items: User[] }>(`/search/users?q=${encodeURIComponent(q)}&per_page=8`)).items;

/** Map a role to the invitation `permissions` name. */
export const roleToInvitation = (r: RepoRole): Invitation['permissions'] =>
  ({ pull: 'read', triage: 'triage', push: 'write', maintain: 'maintain', admin: 'admin' } as const)[r];

// Email notifications (legacy "Email notifications" page: push notification emails)

/**
 * Push email settings. Legacy stores them through the Rails form at
 * `/{o}/{r}/settings/notifications` (no REST endpoint); here they are read and written at
 * `/repos/{o}/{r}/notifications/email` once the server serves it (mocked meanwhile).
 */
export interface EmailNotificationSettings {
  addresses: string[];
  approved_header: string | null;
  active: boolean;
}

export const emailNotifications = (api: Client, r: RepoLocLike) => api.get<EmailNotificationSettings>(`${base(r)}/notifications/email`);
export const updateEmailNotifications = (api: Client, r: RepoLocLike, body: Partial<EmailNotificationSettings>) =>
  send<EmailNotificationSettings>(api, 'PUT', `${base(r)}/notifications/email`, body);
export const clearEmailNotifications = (api: Client, r: RepoLocLike) => send(api, 'DELETE', `${base(r)}/notifications/email`);

/** Legacy hook validation: whitespace separated addresses, at most two, each `x@y`. */
export function emailAddressError(input: string): string | null {
  const list = input.trim().split(/\s+/).filter(Boolean);
  if (!list.length) return 'Address can\'t be blank';
  if (list.length > 2) return 'Address may contain at most two email addresses';
  const bad = list.find((a) => !/^[^@\s]+@[^@\s]+$/.test(a));
  return bad ? `${bad} is not a valid email address` : null;
}
