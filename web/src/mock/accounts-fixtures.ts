/**
 * Fixtures for the dashboard, profile, organisation, notifications and search
 * pages, in the legacy REST shapes (see src/api/*.ts). Dev only: imported by
 * src/mock/accounts.ts, which is loaded only with VITE_GITVAULT_MOCK=1.
 */
import type { GitVaultEvent } from '../api/activity';
import type { Thread } from '../api/notifications';
import type { Organization, Team } from '../api/orgs';
import type { IssueSearchItem } from '../api/search';
import type { Repository, SimpleUser, User } from '../api/users';

const API = 'https://api.gitvault.test';
const WEB = 'https://gitvault.test';
const NOW = Date.parse('2026-12-06T12:00:00Z');
export const ago = (minutes: number): string => new Date(NOW - minutes * 60_000).toISOString().replace(/\.\d{3}Z$/, 'Z');

const PALETTE = ['#0969da', '#8250df', '#1a7f37', '#bf3989', '#bc4c00', '#cf222e', '#116329', '#953800'];
/** Offline identicon-like avatar as an SVG data URI (no network in fixtures). */
export function avatar(login: string, id: number, square = false): string {
  const color = PALETTE[id % PALETTE.length] ?? '#0969da';
  const cells: string[] = [];
  let h = 0;
  for (const c of login) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  for (let y = 0; y < 5; y++)
    for (let x = 0; x < 3; x++) {
      if ((h >> (y * 3 + x)) & 1) {
        cells.push(`<rect x="${x * 14 + 5}" y="${y * 14 + 5}" width="14" height="14"/>`);
        if (x < 2) cells.push(`<rect x="${(4 - x) * 14 + 5}" y="${y * 14 + 5}" width="14" height="14"/>`);
      }
    }
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 80"><rect width="80" height="80" fill="#f0f0f0" rx="${square ? 8 : 0}"/><g fill="${color}">${cells.join('')}</g></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

function simpleUser(login: string, id: number, type: 'User' | 'Organization' = 'User'): SimpleUser {
  return {
    login,
    id,
    node_id: `U_${id}`,
    avatar_url: avatar(login, id, type === 'Organization'),
    gravatar_id: '',
    url: `${API}/users/${login}`,
    html_url: `${WEB}/${login}`,
    followers_url: `${API}/users/${login}/followers`,
    following_url: `${API}/users/${login}/following{/other_user}`,
    repos_url: `${API}/users/${login}/repos`,
    organizations_url: `${API}/users/${login}/orgs`,
    received_events_url: `${API}/users/${login}/received_events`,
    type,
    site_admin: false,
    user_view_type: 'public',
  };
}

type Profile = Partial<Omit<User, keyof SimpleUser>> & { name: string | null };
const profiles: Record<string, [number, Profile]> = {
  dev: [1, { name: 'Dev Eloper', bio: 'Building GitVault. Rust, TypeScript and too many terminals.', company: '@acme', location: 'Lisbon, Portugal', blog: 'https://dev.example.org', twitter_username: 'dev', email: 'dev@example.org', followers: 128, following: 31, public_repos: 6, created_at: '2019-03-14T09:12:00Z' }],
  alice: [2, { name: 'Alice Martin', bio: 'Compilers and other sharp tools.', company: 'Octo Labs', location: 'Berlin', blog: null, twitter_username: null, email: null, followers: 812, following: 12, public_repos: 2, created_at: '2015-07-01T10:00:00Z' }],
  bob: [3, { name: 'Bob Okafor', bio: 'Writes about web performance.', company: null, location: 'Lagos', blog: 'https://bob.example.net', twitter_username: 'bobokafor', email: null, followers: 56, following: 80, public_repos: 1, created_at: '2017-01-20T10:00:00Z' }],
  carol: [4, { name: 'Carol Nguyen', bio: null, company: '@acme', location: null, blog: null, twitter_username: null, email: null, followers: 23, following: 19, public_repos: 0, created_at: '2020-11-02T10:00:00Z' }],
  dave: [5, { name: null, bio: null, company: null, location: 'Montréal', blog: null, twitter_username: null, email: null, followers: 4, following: 2, public_repos: 0, created_at: '2023-05-05T10:00:00Z' }],
};

export const users: Record<string, User> = Object.fromEntries(
  Object.entries(profiles).map(([login, [id, p]]) => [
    login,
    {
      ...simpleUser(login, id),
      name: p.name,
      company: p.company ?? null,
      blog: p.blog ?? null,
      location: p.location ?? null,
      email: p.email ?? null,
      hireable: null,
      bio: p.bio ?? null,
      twitter_username: p.twitter_username ?? null,
      public_repos: p.public_repos ?? 0,
      public_gists: 0,
      followers: p.followers ?? 0,
      following: p.following ?? 0,
      created_at: p.created_at ?? ago(60 * 24 * 400),
      updated_at: ago(60 * 24 * 3),
    } satisfies User,
  ]),
);
export const viewerLogin = 'dev';
export const sUser = (login: string): SimpleUser => {
  const u = users[login];
  if (u) return simpleUser(u.login, u.id);
  const o = orgs[login];
  return simpleUser(login, o?.id ?? 999, o ? 'Organization' : 'User');
};

function organization(login: string, id: number, o: Partial<Organization>): Organization {
  const base = simpleUser(login, id, 'Organization');
  return {
    login,
    id,
    node_id: `O_${id}`,
    url: `${API}/orgs/${login}`,
    repos_url: `${API}/orgs/${login}/repos`,
    events_url: `${API}/orgs/${login}/events`,
    hooks_url: `${API}/orgs/${login}/hooks`,
    issues_url: `${API}/orgs/${login}/issues`,
    members_url: `${API}/orgs/${login}/members{/member}`,
    public_members_url: `${API}/orgs/${login}/public_members{/member}`,
    avatar_url: base.avatar_url,
    description: null,
    name: null,
    company: null,
    blog: null,
    location: null,
    email: null,
    twitter_username: null,
    is_verified: false,
    has_organization_projects: true,
    has_repository_projects: true,
    public_repos: 0,
    public_gists: 0,
    followers: 0,
    following: 0,
    html_url: `${WEB}/${login}`,
    created_at: '2018-02-01T10:00:00Z',
    updated_at: ago(60 * 24),
    archived_at: null,
    type: 'Organization',
    ...o,
  };
}

export const orgs: Record<string, Organization> = {
  acme: organization('acme', 100, { name: 'Acme Corp', description: 'Tools for teams that ship software.', blog: 'https://acme.example.com', location: 'Worldwide', email: 'oss@acme.example.com', is_verified: true, public_repos: 5, followers: 1420, members_count: 4 }),
  'octo-labs': organization('octo-labs', 101, { name: 'Octo Labs', description: 'Research on parsers and language tooling.', location: 'Berlin', public_repos: 1, followers: 210 }),
};

export const orgMembers: Record<string, string[]> = { acme: ['dev', 'carol', 'alice', 'dave'], 'octo-labs': ['alice', 'dev'] };
export const userOrgs: Record<string, string[]> = { dev: ['acme', 'octo-labs'], alice: ['octo-labs', 'acme'], carol: ['acme'], dave: ['acme'] };

const team = (orgLogin: string, id: number, slug: string, name: string, description: string, members: number, repos: number, privacy = 'closed'): Team => ({
  id,
  node_id: `T_${id}`,
  url: `${API}/organizations/${orgs[orgLogin]?.id}/team/${id}`,
  html_url: `${WEB}/orgs/${orgLogin}/teams/${slug}`,
  name,
  slug,
  description,
  privacy,
  notification_setting: 'notifications_enabled',
  permission: 'pull',
  members_url: `${API}/organizations/${orgs[orgLogin]?.id}/team/${id}/members{/member}`,
  repositories_url: `${API}/organizations/${orgs[orgLogin]?.id}/team/${id}/repos`,
  parent: null,
  members_count: members,
  repos_count: repos,
});
export const orgTeams: Record<string, Team[]> = {
  acme: [
    team('acme', 11, 'core', 'Core', 'Owns the platform services and the API.', 3, 4),
    team('acme', 12, 'design', 'Design', 'Design system and product design.', 2, 1),
    team('acme', 13, 'infra', 'Infrastructure', 'Deployments, CI runners and on-call.', 2, 2, 'secret'),
  ],
  'octo-labs': [team('octo-labs', 21, 'research', 'Research', 'Parser research group.', 2, 1)],
};

let repoId = 1000;
function repo(owner: string, name: string, o: Partial<Repository> & { language: string | null }): Repository {
  const id = ++repoId;
  const full = `${owner}/${name}`;
  return {
    id,
    node_id: `R_${id}`,
    name,
    full_name: full,
    private: false,
    owner: sUser(owner),
    html_url: `${WEB}/${full}`,
    description: null,
    fork: false,
    url: `${API}/repos/${full}`,
    homepage: null,
    forks_count: 0,
    stargazers_count: 0,
    watchers_count: 0,
    open_issues_count: 0,
    size: 1200,
    default_branch: 'main',
    topics: [],
    archived: false,
    disabled: false,
    is_template: false,
    mirror_url: null,
    visibility: o.private ? 'private' : 'public',
    license: null,
    pushed_at: ago(60),
    created_at: '2022-01-10T10:00:00Z',
    updated_at: ago(60),
    permissions: { admin: owner === viewerLogin, maintain: owner === viewerLogin, push: owner === viewerLogin, triage: true, pull: true },
    ...o,
  };
}
const mit = { key: 'mit', name: 'MIT License', spdx_id: 'MIT', url: `${API}/licenses/mit`, node_id: 'L_mit' };
const apache = { key: 'apache-2.0', name: 'Apache License 2.0', spdx_id: 'Apache-2.0', url: `${API}/licenses/apache-2.0`, node_id: 'L_apache' };

export const repos: Repository[] = [
  repo('dev', 'hello', { language: 'Rust', description: 'A tiny example repository used to try GitVault end to end.', stargazers_count: 42, forks_count: 7, open_issues_count: 3, topics: ['example', 'rust'], license: mit, pushed_at: ago(35), updated_at: ago(35) }),
  repo('dev', 'dotfiles', { language: 'Shell', description: 'My shell, editor and terminal configuration.', stargazers_count: 12, forks_count: 2, pushed_at: ago(60 * 26), updated_at: ago(60 * 26) }),
  repo('dev', 'notes', { language: null, description: 'Private notes and drafts.', private: true, visibility: 'private', pushed_at: ago(60 * 50), updated_at: ago(60 * 50) }),
  repo('dev', 'parser', { language: 'Rust', description: 'Fork of octo-labs/parser with incremental reparsing experiments.', fork: true, stargazers_count: 1, pushed_at: ago(60 * 24 * 6), updated_at: ago(60 * 24 * 6), license: apache }),
  repo('dev', 'gitvault-cli', { language: 'Go', description: 'Command line client for the GitVault API.', stargazers_count: 88, forks_count: 9, open_issues_count: 5, topics: ['cli', 'gitvault', 'go'], license: mit, pushed_at: ago(60 * 24 * 9), updated_at: ago(60 * 24 * 9) }),
  repo('dev', 'website', { language: 'CSS', description: 'Personal website.', archived: true, stargazers_count: 3, pushed_at: ago(60 * 24 * 300), updated_at: ago(60 * 24 * 300) }),
  repo('dev', 'advent-of-code', { language: 'Python', description: 'Puzzle solutions, one folder per year.', stargazers_count: 5, pushed_at: ago(60 * 24 * 4), updated_at: ago(60 * 24 * 4) }),
  repo('acme', 'platform', { language: 'Rust', description: 'Acme platform services: API gateway, auth and storage.', stargazers_count: 2300, forks_count: 310, open_issues_count: 64, topics: ['api', 'rust', 'platform', 'microservices'], license: apache, pushed_at: ago(12), updated_at: ago(12) }),
  repo('acme', 'web', { language: 'TypeScript', description: 'The Acme web app (React + Vite).', stargazers_count: 940, forks_count: 120, open_issues_count: 31, topics: ['react', 'typescript', 'vite'], license: mit, pushed_at: ago(90), updated_at: ago(90) }),
  repo('acme', 'design-system', { language: 'TypeScript', description: 'Components, tokens and guidelines.', stargazers_count: 510, forks_count: 44, open_issues_count: 12, topics: ['design-system', 'css'], license: mit, pushed_at: ago(60 * 24 * 2), updated_at: ago(60 * 24 * 2) }),
  repo('acme', 'infra', { language: 'HCL', description: 'Terraform and deployment scripts.', private: true, visibility: 'private', open_issues_count: 4, pushed_at: ago(60 * 5), updated_at: ago(60 * 5) }),
  repo('acme', 'handbook', { language: null, description: 'How we work.', stargazers_count: 77, forks_count: 15, is_template: false, pushed_at: ago(60 * 24 * 20), updated_at: ago(60 * 24 * 20) }),
  repo('octo-labs', 'parser', { language: 'Rust', description: 'An error-tolerant incremental parser generator.', stargazers_count: 5600, forks_count: 402, open_issues_count: 88, topics: ['parser', 'rust', 'compiler'], license: apache, pushed_at: ago(60 * 3), updated_at: ago(60 * 3) }),
  repo('alice', 'rust-playground', { language: 'Rust', description: 'Small Rust experiments.', stargazers_count: 31, forks_count: 2, pushed_at: ago(60 * 24), updated_at: ago(60 * 24) }),
  repo('alice', 'type-theory-notes', { language: 'TeX', description: 'Lecture notes on type theory.', stargazers_count: 260, forks_count: 19, license: mit, pushed_at: ago(60 * 24 * 40), updated_at: ago(60 * 24 * 40) }),
  repo('bob', 'blog', { language: 'JavaScript', description: 'Source of bob.example.net.', stargazers_count: 8, pushed_at: ago(60 * 24 * 12), updated_at: ago(60 * 24 * 12) }),
];
export const repoByName = (full: string): Repository | undefined => repos.find((r) => r.full_name === full);
const need = (full: string): Repository => {
  const r = repoByName(full);
  if (!r) throw new Error(`fixture repo ${full} missing`);
  return r;
};

export const starred: Record<string, string[]> = {
  dev: ['octo-labs/parser', 'acme/platform', 'alice/type-theory-notes', 'acme/design-system', 'bob/blog'],
  alice: ['acme/platform', 'dev/hello'],
};
export const follows: Record<string, { followers: string[]; following: string[] }> = {
  dev: { followers: ['alice', 'bob', 'carol', 'dave'], following: ['alice', 'carol'] },
  alice: { followers: ['dev', 'bob'], following: ['dev'] },
  bob: { followers: [], following: ['dev', 'alice'] },
};

const evRepo = (full: string) => {
  const r = need(full);
  return { id: r.id, name: full, url: `${API}/repos/${full}` };
};
const actor = (login: string) => {
  const u = sUser(login);
  return { id: u.id, login, display_login: login, gravatar_id: '', url: u.url, avatar_url: u.avatar_url };
};
let eventId = 40000000000;
function ev(type: string, login: string, full: string, minutesAgo: number, payload: GitVaultEvent['payload'], org?: string): GitVaultEvent {
  const o = org ? orgs[org] : undefined;
  return {
    id: String(++eventId),
    type,
    actor: actor(login),
    repo: evRepo(full),
    payload,
    public: !need(full).private,
    created_at: ago(minutesAgo),
    ...(o ? { org: { id: o.id, login: o.login, gravatar_id: '', url: o.url, avatar_url: o.avatar_url } } : {}),
  };
}

export const receivedEvents: GitVaultEvent[] = [
  ev('PushEvent', 'carol', 'acme/platform', 12, {
    ref: 'refs/heads/main', size: 3, distinct_size: 3, head: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678', before: '0f9e8d7c6b5a49382716051f2e3d4c5b6a798011',
    commits: [
      { sha: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678', message: 'Retry token refresh on 401 from the storage service', author: { name: 'Carol Nguyen', email: 'carol@example.org' }, distinct: true, url: '' },
      { sha: 'b2c3d4e5f60718293a4b5c6d7e8f901234567890', message: 'Add metrics for gateway queue depth', author: { name: 'Carol Nguyen', email: 'carol@example.org' }, distinct: true, url: '' },
      { sha: 'c3d4e5f60718293a4b5c6d7e8f90123456789012', message: 'Bump axum to 0.9', author: { name: 'Carol Nguyen', email: 'carol@example.org' }, distinct: true, url: '' },
    ],
  }, 'acme'),
  ev('WatchEvent', 'alice', 'dev/hello', 45, { action: 'started' }),
  ev('PullRequestEvent', 'alice', 'octo-labs/parser', 60 * 2, { action: 'opened', pull_request: { number: 412, title: 'Incremental reparse of edited ranges', state: 'open', body: 'Reparses only the nodes touched by an edit. Benchmarks in the description below.', additions: 640, deletions: 112, commits: 9 } }, 'octo-labs'),
  ev('IssuesEvent', 'bob', 'acme/web', 60 * 3, { action: 'opened', issue: { number: 1288, title: 'Dark mode: code blocks lose contrast', state: 'open', body: 'In dark mode inline code inside tables is hard to read.', comments: 2 } }, 'acme'),
  ev('ReleaseEvent', 'carol', 'acme/design-system', 60 * 5, { action: 'published', release: { tag_name: 'v4.2.0', name: 'v4.2.0', body: 'New Banner component, token updates and bug fixes.', prerelease: false } }, 'acme'),
  ev('ForkEvent', 'bob', 'dev/gitvault-cli', 60 * 8, { forkee: { full_name: 'bob/gitvault-cli', description: 'Command line client for the GitVault API.' } }),
  ev('CreateEvent', 'alice', 'alice/rust-playground', 60 * 24, { ref: 'async-closures', ref_type: 'branch', master_branch: 'main', description: 'Small Rust experiments.' }),
  ev('IssueCommentEvent', 'carol', 'dev/hello', 60 * 26, { action: 'created', issue: { number: 14, title: 'Document how to run the example against a local server', state: 'open' }, comment: { body: 'I can take this one. Should the README cover the token setup too?' } }),
  ev('PublicEvent', 'alice', 'alice/type-theory-notes', 60 * 24 * 3, {}),
  ev('MemberEvent', 'dev', 'acme/web', 60 * 24 * 4, { action: 'added', member: { login: 'dave' } }, 'acme'),
  ev('WatchEvent', 'carol', 'octo-labs/parser', 60 * 24 * 5, { action: 'started' }, 'octo-labs'),
];

export const userEvents: Record<string, GitVaultEvent[]> = {
  dev: [
    ev('PushEvent', 'dev', 'dev/hello', 35, { ref: 'refs/heads/main', size: 1, distinct_size: 1, head: 'd4e5f60718293a4b5c6d7e8f9012345678901234', before: 'a', commits: [{ sha: 'd4e5f60718293a4b5c6d7e8f9012345678901234', message: 'Read the API base from GITVAULT_URL', author: { name: 'Dev Eloper', email: 'dev@example.org' }, distinct: true, url: '' }] }),
    ev('IssuesEvent', 'dev', 'dev/gitvault-cli', 60 * 30, { action: 'closed', issue: { number: 57, title: 'Support pagination for `repos list`', state: 'closed' } }),
  ],
};

let threadId = 7000;
function thr(full: string, type: Thread['subject']['type'], title: string, reason: Thread['reason'], unread: boolean, minutesAgo: number, number?: number): Thread {
  const id = String(++threadId);
  const r = need(full);
  const kind = type === 'PullRequest' ? 'pulls' : type === 'Issue' ? 'issues' : type === 'Release' ? 'releases' : 'commits';
  const subjectUrl = number ? `${API}/repos/${full}/${kind}/${number}` : null;
  return {
    id,
    repository: r,
    subject: { title, url: subjectUrl, latest_comment_url: subjectUrl, type },
    reason,
    unread,
    updated_at: ago(minutesAgo),
    last_read_at: unread ? null : ago(minutesAgo - 5),
    url: `${API}/notifications/threads/${id}`,
    subscription_url: `${API}/notifications/threads/${id}/subscription`,
  };
}

export function initialThreads(): Thread[] {
  return [
    thr('acme/platform', 'PullRequest', 'Retry token refresh on 401 from the storage service', 'review_requested', true, 10, 2291),
    thr('acme/platform', 'Issue', 'Gateway drops long-lived websocket connections after deploy', 'mention', true, 75, 2287),
    thr('acme/platform', 'PullRequest', 'Bump axum to 0.9', 'subscribed', false, 60 * 6, 2280),
    thr('dev/hello', 'Issue', 'Document how to run the example against a local server', 'author', true, 60 * 26, 14),
    thr('dev/hello', 'PullRequest', 'Add a CI workflow', 'comment', false, 60 * 30, 15),
    thr('octo-labs/parser', 'PullRequest', 'Incremental reparse of edited ranges', 'team_mention', true, 60 * 2, 412),
    thr('octo-labs/parser', 'Release', 'v0.18.0', 'subscribed', false, 60 * 24 * 2, 18),
    thr('acme/web', 'Issue', 'Dark mode: code blocks lose contrast', 'assign', true, 60 * 3, 1288),
    thr('acme/web', 'Commit', 'Fix flaky date picker test', 'ci_activity', false, 60 * 24 * 3, 0),
  ];
}

let issueId = 90000;
function issue(full: string, number: number, title: string, author: string, o: Partial<IssueSearchItem> & { minutesAgo: number }): IssueSearchItem {
  const { minutesAgo, ...rest } = o;
  return {
    id: ++issueId,
    node_id: `I_${issueId}`,
    url: `${API}/repos/${full}/issues/${number}`,
    repository_url: `${API}/repos/${full}`,
    html_url: `${WEB}/${full}/issues/${number}`,
    number,
    title,
    state: 'open',
    state_reason: null,
    locked: false,
    user: sUser(author),
    labels: [],
    assignee: null,
    assignees: [],
    comments: 0,
    created_at: ago(minutesAgo + 60 * 24 * 2),
    updated_at: ago(minutesAgo),
    closed_at: null,
    body: null,
    author_association: 'MEMBER',
    score: 1,
    ...rest,
  };
}
const label = (id: number, name: string, color: string) => ({ id, node_id: `LA_${id}`, url: '', name, color, default: false, description: null });
const prLink = (full: string, n: number, merged = false) => ({ url: `${API}/repos/${full}/pulls/${n}`, html_url: `${WEB}/${full}/pull/${n}`, diff_url: '', patch_url: '', merged_at: merged ? ago(60) : null });

export const issues: IssueSearchItem[] = [
  issue('acme/platform', 2291, 'Retry token refresh on 401 from the storage service', 'carol', { minutesAgo: 10, comments: 4, pull_request: prLink('acme/platform', 2291), labels: [label(1, 'bug', 'd73a4a')], html_url: `${WEB}/acme/platform/pull/2291` }),
  issue('acme/platform', 2287, 'Gateway drops long-lived websocket connections after deploy', 'bob', { minutesAgo: 75, comments: 11, labels: [label(1, 'bug', 'd73a4a'), label(2, 'priority: high', 'b60205')], assignee: sUser('dev'), assignees: [sUser('dev')] }),
  issue('dev/hello', 14, 'Document how to run the example against a local server', 'dev', { minutesAgo: 60 * 26, comments: 3, labels: [label(3, 'documentation', '0075ca')] }),
  issue('dev/hello', 15, 'Add a CI workflow', 'dev', { minutesAgo: 60 * 30, comments: 1, pull_request: prLink('dev/hello', 15), html_url: `${WEB}/dev/hello/pull/15`, draft: true }),
  issue('octo-labs/parser', 412, 'Incremental reparse of edited ranges', 'alice', { minutesAgo: 60 * 2, comments: 7, pull_request: prLink('octo-labs/parser', 412), html_url: `${WEB}/octo-labs/parser/pull/412`, labels: [label(4, 'enhancement', 'a2eeef')] }),
  issue('acme/web', 1288, 'Dark mode: code blocks lose contrast', 'bob', { minutesAgo: 60 * 3, comments: 2, assignee: sUser('dev'), assignees: [sUser('dev')], labels: [label(5, 'design', 'fbca04')] }),
  issue('dev/gitvault-cli', 57, 'Support pagination for `repos list`', 'carol', { minutesAgo: 60 * 30, state: 'closed', closed_at: ago(60 * 30), comments: 5 }),
  issue('acme/web', 1270, 'Migrate settings pages to the new router', 'dev', { minutesAgo: 60 * 24 * 2, comments: 0, pull_request: prLink('acme/web', 1270, true), html_url: `${WEB}/acme/web/pull/1270`, state: 'closed', closed_at: ago(60 * 24) }),
];
