/**
 * Realistic fixtures for the dev mock (VITE_GITVAULT_MOCK=1) and unit tests,
 * shaped like the legacy REST serializers. Times are relative to module load
 * so the relative-time labels read naturally.
 */
import type { Issue, IssueComment, IssueEvent, Label, Milestone, SimpleUser, TimelineItem } from '../issues';

export const OWNER = 'affinepoly';
export const REPO = 'gitvault';
export const API = `http://127.0.0.1:8080/repos/${OWNER}/${REPO}`;
export const WEB = `http://127.0.0.1:8080/${OWNER}/${REPO}`;

const NOW = Date.now();
export const ago = (hours: number) => new Date(NOW - hours * 3600_000).toISOString().replace(/\.\d{3}Z$/, 'Z');

const AVATAR_COLORS = ['#0969da', '#8250df', '#bf3989', '#1a7f37', '#9a6700', '#cf222e', '#0550ae', '#6639ba'];

/** Identicon-like SVG data URI, so the mock needs no avatar server. */
export function avatarFor(login: string, id: number): string {
  const color = AVATAR_COLORS[id % AVATAR_COLORS.length] ?? '#0969da';
  const letter = (login[0] ?? '?').toUpperCase();
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">` +
    `<rect width="64" height="64" fill="${color}"/>` +
    `<text x="32" y="43" font-family="Helvetica,Arial,sans-serif" font-size="30" font-weight="600" fill="#fff" text-anchor="middle">${letter}</text></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

function user(login: string, id: number, type: SimpleUser['type'] = 'User'): SimpleUser {
  return {
    login,
    id,
    node_id: `U_${id}`,
    avatar_url: avatarFor(login, id),
    url: `http://127.0.0.1:8080/users/${login}`,
    html_url: `http://127.0.0.1:8080/${login}`,
    type,
    site_admin: false,
  };
}

export const USERS = {
  affinepoly: user('affinepoly', 1),
  alice: user('alice-chen', 2),
  bart: user('bkowalski', 3),
  dana: user('dana-ramos', 4),
  eli: user('eli-okafor', 5),
  bot: user('gitvault-actions[bot]', 6, 'Bot'),
};

function label(id: number, name: string, color: string, description: string | null, isDefault = true): Label {
  return { id, node_id: `LA_${id}`, url: `${API}/labels/${encodeURIComponent(name)}`, name, color, default: isDefault, description };
}

/** The legacy default label set plus a few repository labels. */
export const LABELS: Label[] = [
  label(1, 'bug', 'd73a4a', "Something isn't working"),
  label(2, 'documentation', '0075ca', 'Improvements or additions to documentation'),
  label(3, 'duplicate', 'cfd3d7', 'This issue or pull request already exists'),
  label(4, 'enhancement', 'a2eeef', 'New feature or request'),
  label(5, 'good first issue', '7057ff', 'Good for newcomers'),
  label(6, 'help wanted', '008672', 'Extra attention is needed'),
  label(7, 'invalid', 'e4e669', "This doesn't seem right"),
  label(8, 'question', 'd876e3', 'Further information is requested'),
  label(9, 'wontfix', 'ffffff', 'This will not be worked on'),
  label(10, 'area: api', '1d76db', 'REST API endpoints', false),
  label(11, 'area: web', 'fbca04', 'Browser frontend', false),
  label(12, 'performance', 'f9d0c4', null, false),
  label(13, 'security', 'b60205', 'Security hardening', false),
  label(14, 'dependencies', '0366d6', 'Pull requests that update a dependency file', false),
];

const L = (name: string): Label => {
  const l = LABELS.find((x) => x.name === name);
  if (!l) throw new Error(`fixture label ${name}`);
  return l;
};

function milestone(id: number, number: number, title: string, open: number, closed: number, due: string | null, description: string | null): Milestone {
  return {
    url: `${API}/milestones/${number}`,
    html_url: `${WEB}/milestone/${number}`,
    labels_url: `${API}/milestones/${number}/labels`,
    id,
    node_id: `MI_${id}`,
    number,
    title,
    description,
    creator: USERS.affinepoly,
    open_issues: open,
    closed_issues: closed,
    state: 'open',
    created_at: ago(24 * 60),
    updated_at: ago(30),
    due_on: due,
    closed_at: null,
  };
}

export const MILESTONES: Milestone[] = [
  milestone(1, 1, 'v0.4: issues and pull requests', 9, 14, ago(-24 * 21), 'Port the issue and pull request surfaces.'),
  milestone(2, 2, 'v0.5: notifications', 4, 1, null, null),
];

const reactions = (url: string, counts: Partial<Record<'+1' | '-1' | 'laugh' | 'hooray' | 'confused' | 'heart' | 'rocket' | 'eyes', number>> = {}) => {
  const r = { url, total_count: 0, '+1': 0, '-1': 0, laugh: 0, hooray: 0, confused: 0, heart: 0, rocket: 0, eyes: 0, ...counts };
  r.total_count = r['+1'] + r['-1'] + r.laugh + r.hooray + r.confused + r.heart + r.rocket + r.eyes;
  return r;
};

interface IssueSeed {
  number: number;
  title: string;
  user: SimpleUser;
  labels?: string[];
  state?: 'open' | 'closed';
  reason?: 'completed' | 'not_planned' | 'duplicate';
  assignees?: SimpleUser[];
  milestone?: number;
  comments?: number;
  age: number;
  updated?: number;
  body?: string;
  pr?: boolean;
  merged?: boolean;
  draft?: boolean;
  locked?: boolean;
}

export function makeIssue(s: IssueSeed): Issue {
  const url = `${API}/issues/${s.number}`;
  const state = s.state ?? 'open';
  return {
    url,
    repository_url: API,
    html_url: `${WEB}/${s.pr ? 'pull' : 'issues'}/${s.number}`,
    id: 1000 + s.number,
    node_id: `I_${1000 + s.number}`,
    number: s.number,
    title: s.title,
    user: s.user,
    labels: (s.labels ?? []).map(L),
    state,
    locked: s.locked ?? false,
    assignees: s.assignees ?? [],
    assignee: s.assignees?.[0] ?? null,
    milestone: s.milestone ? (MILESTONES.find((m) => m.number === s.milestone) ?? null) : null,
    comments: s.comments ?? 0,
    created_at: ago(s.age),
    updated_at: ago(s.updated ?? s.age / 3),
    closed_at: state === 'closed' ? ago((s.updated ?? s.age / 3) + 0.1) : null,
    author_association: s.user.login === OWNER ? 'OWNER' : 'COLLABORATOR',
    active_lock_reason: null,
    ...(s.pr
      ? {
          draft: s.draft ?? false,
          pull_request: {
            url: `${API}/pulls/${s.number}`,
            html_url: `${WEB}/pull/${s.number}`,
            diff_url: `${WEB}/pull/${s.number}.diff`,
            patch_url: `${WEB}/pull/${s.number}.patch`,
            merged_at: s.merged ? ago((s.updated ?? s.age / 3) + 0.1) : null,
          },
        }
      : { sub_issues_summary: { total: 0, completed: 0, percent_completed: 0 } }),
    body: s.body ?? null,
    closed_by: state === 'closed' ? USERS.affinepoly : null,
    reactions: reactions(`${url}/reactions`),
    timeline_url: `${url}/timeline`,
    state_reason: state === 'closed' ? (s.reason ?? 'completed') : null,
  };
}

const { affinepoly, alice, bart, dana, eli, bot } = USERS;

const BODY_42 = `When a pull request is merged with **squash**, the timeline shows the merge commit but the
\`merged\` event references the head commit instead.

### Steps to reproduce

1. Open a pull request from \`feature/x\` into \`main\`
2. Merge it with *Squash and merge*
3. Open the timeline

### Expected

The \`merged\` event links to the squash commit, like legacy did.

\`\`\`json
{ "event": "merged", "commit_id": "6dcb09b5b57875f334f61aebed695e2e4193db5e" }
\`\`\`

- [x] Reproduced on \`main\`
- [ ] Checked the legacy serializer (\`issues_dependency.rb:1579\`)

> Possibly related to #37.
`;

export const ISSUES: Issue[] = [
  makeIssue({ number: 42, title: 'Squash merge timeline event points at the head commit', user: alice, labels: ['bug', 'area: api'], assignees: [bart, alice], milestone: 1, comments: 3, age: 50, updated: 2, body: BODY_42 }),
  makeIssue({ number: 41, title: 'Render issue comment bodies with the markdown pipeline', user: dana, labels: ['enhancement', 'area: web'], assignees: [dana], milestone: 1, comments: 1, age: 70, updated: 20, body: 'The issue view shows raw markdown. Use the same renderer as the README view.' }),
  makeIssue({ number: 40, title: 'Label picker should support keyboard filtering', user: eli, labels: ['area: web', 'good first issue', 'help wanted'], comments: 0, age: 96, body: 'Typing in the label menu should filter the list, like the legacy item picker.' }),
  makeIssue({ number: 39, title: 'Rate limit headers missing on 304 responses', user: bart, labels: ['bug', 'area: api'], assignees: [affinepoly], milestone: 1, comments: 5, age: 120, updated: 30 }),
  makeIssue({ number: 38, title: 'Document the /repos/{owner}/{repo} rewrite', user: affinepoly, labels: ['documentation'], comments: 2, age: 150, updated: 6 }),
  makeIssue({ number: 37, title: 'Timeline pagination drops cross-referenced events', user: alice, labels: ['bug'], state: 'closed', comments: 4, age: 200, updated: 40, milestone: 1, assignees: [alice] }),
  makeIssue({ number: 36, title: 'Add a dark dimmed theme', user: eli, labels: ['enhancement', 'wontfix'], state: 'closed', reason: 'not_planned', comments: 1, age: 260 }),
  makeIssue({ number: 35, title: 'Milestone progress bar ignores closed pull requests', user: dana, labels: ['bug', 'duplicate'], state: 'closed', reason: 'duplicate', comments: 1, age: 300 }),
  makeIssue({ number: 33, title: 'Slow issue search on repositories with 50k issues', user: bart, labels: ['performance', 'area: api'], assignees: [bart, dana, eli], milestone: 2, comments: 12, age: 340, updated: 12 }),
  makeIssue({ number: 32, title: 'Mentions in comments should notify team members', user: affinepoly, labels: ['enhancement'], milestone: 2, comments: 0, age: 400 }),
  makeIssue({ number: 31, title: 'Webhook deliveries retry forever on 410 Gone', user: bot, labels: ['bug', 'security'], comments: 2, age: 430, updated: 100 }),
  makeIssue({ number: 30, title: 'Question: are issue templates supported?', user: eli, labels: ['question'], comments: 3, age: 500, updated: 200, locked: true }),
  makeIssue({ number: 29, title: 'Show sub-issue progress in the issue list', user: dana, labels: ['enhancement', 'area: web'], comments: 0, age: 520 }),
  makeIssue({ number: 28, title: 'Transfer issue loses its labels', user: alice, labels: ['bug'], state: 'closed', comments: 2, age: 600 }),
  makeIssue({ number: 27, title: 'Allow locking conversations with a reason', user: bart, labels: ['enhancement', 'area: api'], comments: 1, age: 650, assignees: [bart] }),
  makeIssue({ number: 26, title: 'Assignee avatars overlap the comment count on narrow screens', user: eli, labels: ['bug', 'area: web', 'good first issue'], comments: 0, age: 700 }),
  makeIssue({ number: 25, title: 'Reactions endpoint returns 500 for unknown content', user: dana, labels: ['bug', 'invalid'], state: 'closed', reason: 'not_planned', comments: 1, age: 800 }),
  makeIssue({ number: 24, title: 'Port the milestones page', user: affinepoly, labels: ['area: web'], milestone: 2, comments: 0, age: 900 }),
  makeIssue({ number: 23, title: 'Closed-by-pull-request references in the issue sidebar', user: alice, labels: ['enhancement'], comments: 6, age: 1000, updated: 300 }),
  makeIssue({ number: 22, title: 'Issue numbers collide after repository transfer', user: bart, labels: ['bug', 'security'], state: 'closed', comments: 9, age: 1100 }),
  makeIssue({ number: 21, title: 'Support `no:assignee` in the issue search', user: dana, labels: ['enhancement', 'help wanted'], comments: 0, age: 1200 }),
  makeIssue({ number: 20, title: 'Keyboard shortcut to jump to the comment box', user: eli, labels: ['area: web'], comments: 1, age: 1300 }),
  makeIssue({ number: 19, title: 'Event list ignores the per_page parameter', user: alice, labels: ['bug', 'area: api'], state: 'closed', comments: 3, age: 1400 }),
  makeIssue({ number: 18, title: 'Pin up to three issues per repository', user: affinepoly, labels: ['enhancement'], comments: 0, age: 1500 }),
  makeIssue({ number: 17, title: 'Add the issue form schema validator', user: bart, labels: ['enhancement'], comments: 2, age: 1600 }),
  makeIssue({ number: 16, title: 'Label colours are too light in dark mode', user: dana, labels: ['bug', 'area: web'], comments: 4, age: 1700 }),
  makeIssue({ number: 15, title: 'Export issues as CSV', user: eli, labels: ['enhancement', 'wontfix'], state: 'closed', reason: 'not_planned', comments: 0, age: 1800 }),
  makeIssue({ number: 14, title: 'Search by milestone title with spaces', user: alice, labels: ['bug'], comments: 1, age: 1900 }),
  makeIssue({ number: 13, title: 'Timeline should show renamed-title events', user: bart, labels: ['enhancement', 'area: web'], state: 'closed', comments: 2, age: 2000 }),
  makeIssue({ number: 12, title: 'Assignees endpoint lists users without push access', user: dana, labels: ['bug', 'security'], comments: 0, age: 2100 }),
];

const commentUrl = (id: number) => `${API}/issues/comments/${id}`;

export function makeComment(issue: number, id: number, u: SimpleUser, hours: number, body: string, assoc = 'COLLABORATOR', react = {}): IssueComment {
  return {
    url: commentUrl(id),
    html_url: `${WEB}/issues/${issue}#issuecomment-${id}`,
    issue_url: `${API}/issues/${issue}`,
    id,
    node_id: `IC_${id}`,
    user: u,
    created_at: ago(hours),
    updated_at: ago(hours),
    body,
    author_association: assoc,
    reactions: reactions(`${commentUrl(id)}/reactions`, react),
    minimized: null,
  };
}

let eventId = 9000;
export function makeEvent<E extends IssueEvent['event']>(event: E, actor: SimpleUser, hours: number, extra: Record<string, unknown> = {}): IssueEvent {
  const id = eventId++;
  return {
    id,
    node_id: `E_${id}`,
    url: `${API}/issues/events/${id}`,
    actor,
    event,
    commit_id: null,
    commit_url: null,
    created_at: ago(hours),
    ...extra,
  } as IssueEvent;
}

export const timelineComment = (issue: number, id: number, u: SimpleUser, hours: number, body: string, assoc?: string, react?: object): TimelineItem => ({
  ...makeComment(issue, id, u, hours, body, assoc, react),
  event: 'commented',
  actor: u,
});

/** Timelines by issue number (issues without an entry have an empty timeline). */
export const TIMELINES: Record<number, TimelineItem[]> = {
  42: [
    makeEvent('labeled', alice, 49.9, { label: { name: 'bug', color: 'd73a4a' } }),
    makeEvent('labeled', alice, 49.9, { label: { name: 'area: api', color: '1d76db' } }),
    makeEvent('assigned', bart, 48, { assignee: bart, assigner: affinepoly }),
    makeEvent('milestoned', affinepoly, 48, { milestone: { title: 'v0.4: issues and pull requests' } }),
    timelineComment(42, 501, bart, 30, "I can reproduce this. The serializer reads `merge_commit_sha` from the pull request before the squash commit is written.\n\nI'll take a look.", 'COLLABORATOR', { '+1': 2, eyes: 1 }),
    makeEvent('renamed', alice, 29, { rename: { from: 'Squash merge points at the wrong commit', to: 'Squash merge timeline event points at the head commit' } }),
    makeEvent('referenced', bart, 20, { commit_id: '3f9a1c2d4b5e6f708192a3b4c5d6e7f8091a2b3c', commit_url: `${API}/commits/3f9a1c2d4b5e6f708192a3b4c5d6e7f8091a2b3c` }),
    timelineComment(42, 502, alice, 12, 'Thanks! The legacy code path is in `commit_id_for`; it prefers the merge commit when the pull request is merged.', 'OWNER'),
    makeEvent('assigned', alice, 11, { assignee: alice, assigner: alice }),
    timelineComment(42, 503, dana, 2, 'Would it make sense to add a regression test with the in-memory store?'),
  ],
  41: [
    makeEvent('labeled', dana, 69, { label: { name: 'enhancement', color: 'a2eeef' } }),
    timelineComment(41, 511, eli, 20, 'The README view already has a renderer we can reuse.'),
  ],
  37: [
    timelineComment(37, 521, bart, 150, 'Looks like the cursor is reset after the first page.'),
    makeEvent('closed', alice, 40, { state_reason: 'completed' }),
    makeEvent('reopened', bart, 39, { state_reason: 'reopened' }),
    makeEvent('closed', alice, 38, { state_reason: 'completed', commit_id: '9b8c7d6e5f4a3b2c1d0e9f8a7b6c5d4e3f2a1b0c', commit_url: `${API}/commits/9b8c7d6e5f4a3b2c1d0e9f8a7b6c5d4e3f2a1b0c` }),
  ],
  36: [makeEvent('closed', affinepoly, 200, { state_reason: 'not_planned' })],
  30: [
    timelineComment(30, 531, affinepoly, 400, 'Not yet; issue forms are planned for v0.6.', 'OWNER'),
    makeEvent('locked', affinepoly, 200, { lock_reason: 'resolved' }),
  ],
};
