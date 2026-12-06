/**
 * Search. Shapes: `crates/api/gitvault-api-search/src/json.rs`
 * (`{total_count, incomplete_results, items}`, items carry `score`).
 */
import type { Client } from './client';
import { qs } from './http';
import type { Repository, SimpleUser } from './users';

export interface SearchResult<T> {
  total_count: number;
  incomplete_results: boolean;
  items: T[];
}

export interface SearchLabel {
  id: number;
  node_id: string;
  url: string;
  name: string;
  color: string;
  default: boolean;
  description: string | null;
}

export interface IssueSearchItem {
  id: number;
  node_id: string;
  url: string;
  repository_url: string;
  html_url: string;
  number: number;
  title: string;
  state: 'open' | 'closed';
  state_reason?: string | null;
  locked: boolean;
  user: SimpleUser;
  labels: SearchLabel[];
  assignee: SimpleUser | null;
  assignees: SimpleUser[];
  comments: number;
  created_at: string;
  updated_at: string;
  closed_at: string | null;
  draft?: boolean;
  pull_request?: { url: string; html_url: string; diff_url: string; patch_url: string; merged_at: string | null };
  body: string | null;
  author_association?: string;
  score: number;
}

export interface UserSearchItem extends SimpleUser {
  score: number;
}

export interface SearchOptions {
  sort?: string;
  order?: 'asc' | 'desc';
  page?: number;
  per_page?: number;
}

const run = <T,>(api: Client, kind: string, q: string, o: SearchOptions): Promise<SearchResult<T>> =>
  api.get(`/search/${kind}${qs({ q, per_page: 10, ...o })}`);

export const searchRepositories = (api: Client, q: string, o: SearchOptions = {}) => run<Repository>(api, 'repositories', q, o);
export const searchIssues = (api: Client, q: string, o: SearchOptions = {}) => run<IssueSearchItem>(api, 'issues', q, o);
export const searchUsers = (api: Client, q: string, o: SearchOptions = {}) => run<UserSearchItem>(api, 'users', q, o);

/** `owner/name` from an issue's `repository_url` (`.../repos/{owner}/{name}`). */
export function repoFromUrl(url: string): { owner: string; name: string } {
  const parts = url.split('/');
  return { owner: parts[parts.length - 2] ?? '', name: parts[parts.length - 1] ?? '' };
}
