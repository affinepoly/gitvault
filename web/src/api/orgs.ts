/**
 * Organisations, their repositories, members and teams. Shapes:
 * `crates/api/gitvault-api-accounts/src/body.rs` (`organization_hash`, `team_hash`).
 */
import type { Client } from './client';
import { qs, seg } from './http';
import type { ListOptions, OrgSummary, Repository, SimpleUser } from './users';

export interface Organization extends OrgSummary {
  name: string | null;
  company: string | null;
  blog: string | null;
  location: string | null;
  email: string | null;
  twitter_username: string | null;
  is_verified: boolean;
  has_organization_projects: boolean;
  has_repository_projects: boolean;
  public_repos: number;
  public_gists: number;
  followers: number;
  following: number;
  html_url: string;
  created_at: string;
  updated_at: string;
  archived_at: string | null;
  type: 'Organization';
  /** Members only. */
  total_private_repos?: number;
  owned_private_repos?: number;
  members_count?: number;
}

export interface Team {
  id: number;
  node_id: string;
  url: string;
  html_url: string;
  name: string;
  slug: string;
  description: string | null;
  privacy: 'closed' | 'secret' | string;
  notification_setting?: string;
  permission: string;
  members_url: string;
  repositories_url: string;
  parent: Omit<Team, 'parent'> | null;
  /** Detail endpoint only. */
  members_count?: number;
  repos_count?: number;
}

export type OrgRepoType = 'all' | 'public' | 'private' | 'forks' | 'sources' | 'member';

export const org = (api: Client, login: string): Promise<Organization> => api.get(`/orgs/${seg(login)}`);

export const orgRepos = (
  api: Client,
  login: string,
  o: ListOptions & { type?: OrgRepoType; sort?: 'created' | 'updated' | 'pushed' | 'full_name'; direction?: 'asc' | 'desc' } = {},
): Promise<Repository[]> => api.get(`/orgs/${seg(login)}/repos${qs({ sort: 'updated', per_page: 30, ...o })}`);

export const orgMembers = (api: Client, login: string, o: ListOptions & { role?: 'all' | 'admin' | 'member' } = {}): Promise<SimpleUser[]> =>
  api.get(`/orgs/${seg(login)}/members${qs({ per_page: 30, ...o })}`);

export const orgTeam = (api: Client, login: string, slug: string): Promise<Team> => api.get(`/orgs/${seg(login)}/teams/${seg(slug)}`);
export const teamMembers = (api: Client, login: string, slug: string, o: ListOptions = {}): Promise<SimpleUser[]> =>
  api.get(`/orgs/${seg(login)}/teams/${seg(slug)}/members${qs({ per_page: 30, ...o })}`);

export const orgTeams = (api: Client, login: string, o: ListOptions = {}): Promise<Team[]> =>
  api.get(`/orgs/${seg(login)}/teams${qs({ per_page: 30, ...o })}`);
