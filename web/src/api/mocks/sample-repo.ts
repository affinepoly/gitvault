/**
 * The sample repository of the dev mock (VITE_GITVAULT_MOCK=1): one in-memory `GET /repos/{o}/{r}`
 * body per repository, shared by every mock that needs it (settings writes it; the repository
 * layout, the issue and pull request pages and the settings pages all read the same object).
 * Counters derived from other mock stores are computed when the body is served, so the Issues
 * tab counter always equals the open issues and pull requests the issue mock lists
 * (REST `open_issues_count` counts both).
 */
import type { RepoSettings } from '../settings/repo';
import { issues } from './issues';

export const ORGS = new Set(['acme', 'octo-labs']);

const isoAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString().replace(/\.\d{3}Z$/, 'Z');
const keyOf = (m: RegExpMatchArray) => `${decodeURIComponent(m[1] ?? '')}/${decodeURIComponent(m[2] ?? '')}`;

const repos = new Map<string, RepoSettings>();
const deleted = new Set<string>();

function seed(owner: string, name: string): RepoSettings {
  return {
    id: 4242,
    name,
    full_name: `${owner}/${name}`,
    description: 'Self-hosted Git forge',
    homepage: 'https://gitvault.dev',
    private: false,
    visibility: 'public',
    default_branch: 'main',
    html_url: `http://127.0.0.1:8080/${owner}/${name}`,
    owner: { login: owner, type: ORGS.has(owner) ? 'Organization' : 'User' },
    fork: false,
    archived: false,
    is_template: false,
    topics: ['git', 'rust', 'forge'],
    has_issues: true,
    has_projects: true,
    has_wiki: true,
    has_discussions: false,
    has_pages: true,
    has_downloads: true,
    allow_merge_commit: true,
    allow_squash_merge: true,
    allow_rebase_merge: true,
    allow_auto_merge: false,
    allow_update_branch: false,
    delete_branch_on_merge: false,
    allow_forking: true,
    web_commit_signoff_required: false,
    squash_merge_commit_title: 'COMMIT_OR_PR_TITLE',
    squash_merge_commit_message: 'COMMIT_MESSAGES',
    merge_commit_title: 'MERGE_MESSAGE',
    merge_commit_message: 'PR_TITLE',
    open_issues_count: 0, // live, see repositoryResponse
    stargazers_count: 128,
    forks_count: 12,
    subscribers_count: 9,
    permissions: { admin: true, maintain: true, push: true, triage: true, pull: true },
    created_at: '2024-03-01T09:00:00Z',
    updated_at: isoAgo(60),
    pushed_at: isoAgo(30),
  };
}

/** The repository for a `^/repos/(owner)/(name)` match, created on first use; `null` once deleted. */
export function mockRepo(m: RegExpMatchArray): RepoSettings | null {
  const k = keyOf(m);
  if (deleted.has(k)) return null;
  let r = repos.get(k);
  if (!r) {
    const [owner = '', name = ''] = k.split('/');
    r = seed(owner, name);
    repos.set(k, r);
  }
  return r;
}

export function renameMockRepo(from: string, owner: string, name: string): void {
  const r = repos.get(from);
  if (!r) return;
  repos.delete(from);
  r.name = name;
  r.full_name = `${owner}/${name}`;
  r.html_url = `http://127.0.0.1:8080/${owner}/${name}`;
  repos.set(`${owner}/${name}`, r);
}

export function deleteMockRepo(k: string): void {
  deleted.add(k);
}

/** The body served for the repository, with live counters. */
export function repositoryResponse(r: RepoSettings): RepoSettings {
  return { ...r, open_issues_count: issues.filter((i) => i.state === 'open').length };
}
