/**
 * Typed client for the pull request endpoints (crates/api/gitvault-api-pulls:
 * list, get, create, update, merge, commits, files, reviews, requested
 * reviewers). Shapes follow `pull_request_hash` (pulls_dependency.rb) as
 * serialized by crates/api/gitvault-api-pulls/src/serial.rs. The Rust
 * serializer returns `labels`, `assignees` and `milestone` empty for now;
 * the conversation tab reads those from the issue endpoint instead
 * (a pull request is also an issue).
 */
import type { Client } from './client';
import { countItems, getPage, qs, repoBase, request, type Page, type Query } from './http';
import type { AuthorAssociation, Label, Milestone, SimpleUser } from './issues';
import type { Commit, FileChange } from './types';

export interface PullSide {
  label: string;
  ref: string;
  sha: string;
  user: SimpleUser | null;
  repo: { id: number; name: string; full_name: string; owner?: SimpleUser } | null;
}

export interface PullRequest {
  url: string;
  id: number;
  node_id: string;
  html_url: string;
  diff_url: string;
  patch_url: string;
  issue_url: string;
  number: number;
  state: 'open' | 'closed';
  locked: boolean;
  title: string;
  user: SimpleUser | null;
  body: string | null;
  created_at: string | null;
  updated_at: string | null;
  closed_at: string | null;
  merged_at: string | null;
  merge_commit_sha: string | null;
  assignees: SimpleUser[];
  requested_reviewers: SimpleUser[];
  requested_teams: unknown[];
  labels: Label[];
  milestone: Milestone | null;
  draft: boolean;
  head: PullSide;
  base: PullSide;
  author_association: AuthorAssociation | string;
  auto_merge: unknown;
  assignee: SimpleUser | null;
  active_lock_reason: string | null;
}

/** `mergeable_state` values (pull_request_mergeability): clean, unstable, blocked, behind, dirty, draft, unknown. */
export type MergeableState = 'clean' | 'unstable' | 'blocked' | 'behind' | 'dirty' | 'draft' | 'has_hooks' | 'unknown' | string;

/** The `full: true` body of `GET /pulls/{number}`. */
export interface PullRequestFull extends PullRequest {
  merged: boolean;
  mergeable: boolean | null;
  rebaseable: boolean | null;
  mergeable_state: MergeableState;
  merged_by: SimpleUser | null;
  comments: number;
  review_comments: number;
  maintainer_can_modify: boolean;
  commits: number;
  additions: number;
  deletions: number;
  changed_files: number;
}

export type ReviewState = 'APPROVED' | 'CHANGES_REQUESTED' | 'COMMENTED' | 'DISMISSED' | 'PENDING';

export interface Review {
  id: number;
  node_id: string;
  user: SimpleUser | null;
  body: string;
  state: ReviewState | string;
  html_url: string;
  pull_request_url: string;
  author_association: AuthorAssociation | string;
  submitted_at?: string;
  commit_id: string;
}

export type MergeMethod = 'merge' | 'squash' | 'rebase';
export type PullSort = 'created' | 'updated' | 'popularity' | 'long-running';

export interface PullListParams {
  state?: 'open' | 'closed' | 'all';
  head?: string;
  base?: string;
  sort?: PullSort;
  direction?: 'asc' | 'desc';
  per_page?: number;
  page?: number;
}

export interface PullCreate {
  title: string;
  head: string;
  base: string;
  body?: string;
  draft?: boolean;
  maintainer_can_modify?: boolean;
}

export interface PullUpdate {
  title?: string;
  body?: string;
  state?: 'open' | 'closed';
  base?: string;
}

const base = (owner: string, repo: string) => `${repoBase(owner, repo)}/pulls`;

export function listPulls(c: Client, owner: string, repo: string, p: PullListParams = {}): Promise<Page<PullRequest>> {
  return getPage<PullRequest>(c, `${base(owner, repo)}${qs(p as Query)}`);
}

export function countPulls(c: Client, owner: string, repo: string, p: PullListParams = {}): Promise<number> {
  const { page: _page, per_page: _pp, ...rest } = p;
  return countItems(c, base(owner, repo), rest as Query);
}

export async function getPull(c: Client, owner: string, repo: string, number: number): Promise<PullRequestFull> {
  return (await request<PullRequestFull>(c, 'GET', `${base(owner, repo)}/${number}`)).data;
}

export async function createPull(c: Client, owner: string, repo: string, body: PullCreate): Promise<PullRequestFull> {
  return (await request<PullRequestFull>(c, 'POST', base(owner, repo), body)).data;
}

export async function updatePull(c: Client, owner: string, repo: string, number: number, body: PullUpdate): Promise<PullRequestFull> {
  return (await request<PullRequestFull>(c, 'PATCH', `${base(owner, repo)}/${number}`, body)).data;
}

export interface MergeResult {
  sha: string;
  merged: boolean;
  message: string;
}

export async function mergePull(
  c: Client,
  owner: string,
  repo: string,
  number: number,
  body: { merge_method?: MergeMethod; commit_title?: string; commit_message?: string; sha?: string } = {},
): Promise<MergeResult> {
  return (await request<MergeResult>(c, 'PUT', `${base(owner, repo)}/${number}/merge`, body)).data;
}

/** Commits of the pull request, oldest first. The endpoint sends no `Link` header; pages are read until a short one. */
export async function listPullCommits(c: Client, owner: string, repo: string, number: number): Promise<Commit[]> {
  const out: Commit[] = [];
  for (let page = 1; page <= 10; page++) {
    const r = await request<Commit[]>(c, 'GET', `${base(owner, repo)}/${number}/commits${qs({ per_page: 100, page })}`);
    out.push(...(r.data ?? []));
    if ((r.data?.length ?? 0) < 100) break;
  }
  return out;
}

/** Changed files, following `rel="next"` (the endpoint caps the collection at 3000). */
export async function listPullFiles(c: Client, owner: string, repo: string, number: number): Promise<FileChange[]> {
  const out: FileChange[] = [];
  let page: number | undefined = 1;
  for (let i = 0; page && i < 30; i++) {
    const r: Page<FileChange> = await getPage<FileChange>(c, `${base(owner, repo)}/${number}/files${qs({ per_page: 100, page })}`);
    out.push(...r.items);
    page = r.links.next;
  }
  return out;
}

export async function listReviews(c: Client, owner: string, repo: string, number: number): Promise<Review[]> {
  return (await request<Review[]>(c, 'GET', `${base(owner, repo)}/${number}/reviews${qs({ per_page: 100 })}`)).data ?? [];
}

export async function createReview(
  c: Client,
  owner: string,
  repo: string,
  number: number,
  body: { event: 'APPROVE' | 'REQUEST_CHANGES' | 'COMMENT'; body?: string; commit_id?: string },
): Promise<Review> {
  return (await request<Review>(c, 'POST', `${base(owner, repo)}/${number}/reviews`, body)).data;
}

export async function requestReviewers(c: Client, owner: string, repo: string, number: number, reviewers: string[]): Promise<PullRequest> {
  return (await request<PullRequest>(c, 'POST', `${base(owner, repo)}/${number}/requested_reviewers`, { reviewers })).data;
}

export async function removeRequestedReviewers(c: Client, owner: string, repo: string, number: number, reviewers: string[]): Promise<PullRequest> {
  return (await request<PullRequest>(c, 'DELETE', `${base(owner, repo)}/${number}/requested_reviewers`, { reviewers })).data;
}

/**
 * Legacy `reviewDecision`: the latest non-comment review per reviewer decides; any
 * CHANGES_REQUESTED wins over APPROVED. `null` when nobody approved or requested changes.
 */
export function reviewDecision(reviews: Review[]): 'APPROVED' | 'CHANGES_REQUESTED' | null {
  const latest = new Map<string, string>();
  for (const r of reviews) {
    if (!r.user || (r.state !== 'APPROVED' && r.state !== 'CHANGES_REQUESTED' && r.state !== 'DISMISSED')) continue;
    latest.set(r.user.login, r.state);
  }
  const states = [...latest.values()];
  if (states.includes('CHANGES_REQUESTED')) return 'CHANGES_REQUESTED';
  if (states.includes('APPROVED')) return 'APPROVED';
  return null;
}
