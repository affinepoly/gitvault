/**
 * Users, their repositories, stars, organisations and follows. Shapes follow
 * the legacy serializers (`crates/api/gitvault-api-accounts/src/body.rs`,
 * `gitvault-api-repo-admin/src/serial.rs` for starred repositories).
 */
import type { Client } from './client';
import { qs, seg, send } from './http';

/** `simple_user_hash`: the user summary nested in other resources. */
export interface SimpleUser {
  login: string;
  id: number;
  node_id: string;
  avatar_url: string;
  gravatar_id: string;
  url: string;
  html_url: string;
  followers_url?: string;
  following_url?: string;
  repos_url?: string;
  organizations_url?: string;
  received_events_url?: string;
  type: 'User' | 'Organization' | 'Bot' | string;
  site_admin: boolean;
  user_view_type?: string;
  name?: string | null;
}

/** `user_hash` (public profile); private fields appear for the authenticated user. */
export interface User extends SimpleUser {
  name: string | null;
  company: string | null;
  blog: string | null;
  location: string | null;
  email: string | null;
  hireable: boolean | null;
  bio: string | null;
  twitter_username: string | null;
  public_repos: number;
  public_gists: number;
  followers: number;
  following: number;
  created_at: string;
  updated_at: string;
  /** Authenticated user only. */
  private_gists?: number;
  total_private_repos?: number;
  owned_private_repos?: number;
  disk_usage?: number;
  collaborators?: number;
  two_factor_authentication?: boolean;
  plan?: { name: string; space: number; private_repos: number; collaborators: number };
}

export interface License {
  key: string;
  name: string;
  spdx_id: string | null;
  url: string | null;
  node_id: string;
}

/** `repository_hash` as listed by `/user/repos`, `/users/{u}/repos`, `/orgs/{o}/repos`, search. */
export interface Repository {
  id: number;
  node_id: string;
  name: string;
  full_name: string;
  private: boolean;
  owner: SimpleUser;
  html_url: string;
  description: string | null;
  fork: boolean;
  url: string;
  homepage?: string | null;
  language: string | null;
  forks_count: number;
  stargazers_count: number;
  watchers_count: number;
  open_issues_count: number;
  size?: number;
  default_branch: string;
  topics?: string[];
  archived: boolean;
  disabled?: boolean;
  is_template?: boolean;
  mirror_url?: string | null;
  visibility?: 'public' | 'private' | 'internal' | string;
  license: License | null;
  pushed_at: string | null;
  created_at: string;
  updated_at: string;
  permissions?: { admin: boolean; maintain?: boolean; push: boolean; triage?: boolean; pull: boolean };
  /** Search results only. */
  score?: number;
}

/** `organization_simple_hash`, as in `/users/{u}/orgs`. */
export interface OrgSummary {
  login: string;
  id: number;
  node_id: string;
  url: string;
  repos_url: string;
  events_url: string;
  hooks_url: string;
  issues_url: string;
  members_url: string;
  public_members_url: string;
  avatar_url: string;
  description: string | null;
}

export type RepoListType = 'all' | 'owner' | 'public' | 'private' | 'member';
export type RepoSort = 'created' | 'updated' | 'pushed' | 'full_name';

export interface ListOptions {
  page?: number;
  per_page?: number;
}
export interface RepoListOptions extends ListOptions {
  type?: RepoListType;
  sort?: RepoSort;
  direction?: 'asc' | 'desc';
}

export const viewer = (api: Client): Promise<User> => api.get('/user');
export const user = (api: Client, login: string): Promise<User> => api.get(`/users/${seg(login)}`);

/** Repositories the authenticated user can access (`GET /user/repos`). */
export const viewerRepos = (api: Client, o: RepoListOptions & { affiliation?: string } = {}): Promise<Repository[]> =>
  api.get(`/user/repos${qs({ sort: 'pushed', per_page: 30, ...o })}`);

export const userRepos = (api: Client, login: string, o: RepoListOptions = {}): Promise<Repository[]> =>
  api.get(`/users/${seg(login)}/repos${qs({ type: 'owner', sort: 'full_name', per_page: 30, ...o })}`);

export const userStarred = (api: Client, login: string, o: ListOptions & { sort?: 'created' | 'updated'; direction?: 'asc' | 'desc' } = {}): Promise<Repository[]> =>
  api.get(`/users/${seg(login)}/starred${qs({ per_page: 30, ...o })}`);

/** `PUT /user/starred/{owner}/{repo}` (204). */
export const starRepo = (api: Client, owner: string, repo: string): Promise<void> => send(api, 'PUT', `/user/starred/${seg(owner)}/${seg(repo)}`);
/** `DELETE /user/starred/{owner}/{repo}` (204). */
export const unstarRepo = (api: Client, owner: string, repo: string): Promise<void> => send(api, 'DELETE', `/user/starred/${seg(owner)}/${seg(repo)}`);

/** `PUT /user/following/{login}` (204). */
export const followUser = (api: Client, login: string): Promise<void> => send(api, 'PUT', `/user/following/${seg(login)}`);
/** `DELETE /user/following/{login}` (204). */
export const unfollowUser = (api: Client, login: string): Promise<void> => send(api, 'DELETE', `/user/following/${seg(login)}`);

export const userOrgs = (api: Client, login: string): Promise<OrgSummary[]> => api.get(`/users/${seg(login)}/orgs`);
export const followers = (api: Client, login: string, o: ListOptions = {}): Promise<SimpleUser[]> =>
  api.get(`/users/${seg(login)}/followers${qs({ per_page: 30, ...o })}`);
export const following = (api: Client, login: string, o: ListOptions = {}): Promise<SimpleUser[]> =>
  api.get(`/users/${seg(login)}/following${qs({ per_page: 30, ...o })}`);
