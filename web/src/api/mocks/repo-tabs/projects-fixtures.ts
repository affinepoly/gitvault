/**
 * Fixtures for the Projects mocks: two owner projects with fields, views and
 * items shaped like `projects_v2_dependency.rb`. The owner login is filled in
 * per request, so they work with any repository.
 */
import type { ItemLabel, ProjectField, ProjectItem, ProjectV2, ProjectView, SelectOption } from '../../projects';
import type { SimpleUser } from '../../issues';

const user = (login: string, id: number): SimpleUser => ({ login, id, type: 'User', avatar_url: '' });
export const PEOPLE = { alice: user('alice-chen', 11), bob: user('bkowalski', 12), dana: user('dana-ramos', 13), eli: user('eli-okafor', 14) };

const raw = (s: string) => ({ raw: s, html: s });
const opt = (id: string, name: string, color: string, description = ''): SelectOption => ({ id, name: raw(name), description: raw(description), color });

export function projectsFor(owner: SimpleUser): ProjectV2[] {
  const p = (n: number, title: string, short: string, extra: Partial<ProjectV2>): ProjectV2 => ({
    id: 4000 + n,
    node_id: `PVT_mock${n}`,
    owner,
    creator: PEOPLE.alice,
    title,
    description: short,
    public: true,
    closed_at: null,
    created_at: '2026-09-01T10:00:00Z',
    updated_at: '2026-12-01T10:00:00Z',
    number: n,
    short_description: short,
    deleted_at: null,
    deleted_by: null,
    state: 'open',
    latest_status_update: null,
    is_template: false,
    ...extra,
  });
  return [
    p(1, 'GitVault roadmap', 'Milestones and work in progress for the Rust rewrite.', { updated_at: '2026-12-05T16:20:00Z', created_at: '2026-08-12T09:00:00Z' }),
    p(2, 'Web frontend parity', 'Porting the legacy UI to Primer React, page by page.', { updated_at: '2026-12-04T11:00:00Z', created_at: '2026-10-02T09:00:00Z' }),
    p(3, 'Bug triage', '', { public: false, updated_at: '2026-11-20T08:30:00Z', created_at: '2026-09-15T09:00:00Z' }),
    p(4, 'Release 0.3', 'Shipped in November.', { state: 'closed', closed_at: '2026-11-30T12:00:00Z', updated_at: '2026-11-30T12:00:00Z', created_at: '2026-07-01T09:00:00Z' }),
    p(5, 'Sprint board template', 'Status, iteration and estimate fields ready to copy.', { is_template: true, updated_at: '2026-10-10T08:00:00Z' }),
  ];
}

export const STATUS = [
  opt('st_todo', 'Todo', 'GREEN', 'This item has not been started'),
  opt('st_prog', 'In progress', 'YELLOW', 'This is actively being worked on'),
  opt('st_review', 'In review', 'PURPLE', 'Waiting for a review'),
  opt('st_done', 'Done', 'BLUE', 'This has been completed'),
];
export const PRIORITY = [opt('pr_p0', 'P0', 'RED'), opt('pr_p1', 'P1', 'ORANGE'), opt('pr_p2', 'P2', 'GRAY')];

export function fieldsFor(projectUrl: string): ProjectField[] {
  const f = (id: number, name: string, data_type: string, extra: Partial<ProjectField> = {}): ProjectField => ({
    id,
    name,
    data_type,
    created_at: '2026-08-12T09:00:00Z',
    updated_at: '2026-08-12T09:00:00Z',
    node_id: `PVTF_mock${id}`,
    project_url: projectUrl,
    ...extra,
  });
  return [
    f(101, 'Title', 'title'),
    f(102, 'Assignees', 'assignees'),
    f(103, 'Status', 'single_select', { options: STATUS }),
    f(104, 'Labels', 'labels'),
    f(105, 'Repository', 'repository'),
    f(106, 'Priority', 'single_select', { options: PRIORITY }),
    f(107, 'Estimate', 'number'),
    f(108, 'Target date', 'date'),
  ];
}

export function viewsFor(projectUrl: string, htmlBase: string): ProjectView[] {
  const v = (number: number, name: string, layout: string, extra: Partial<ProjectView> = {}): ProjectView => ({
    id: 600 + number,
    number,
    name,
    layout,
    node_id: `PVTV_mock${number}`,
    project_url: projectUrl,
    html_url: `${htmlBase}/views/${number}`,
    filter: null,
    visible_fields: [],
    sort_by: [],
    group_by: [],
    vertical_group_by: [],
    ...extra,
  });
  return [
    v(1, 'Team board', 'board', { vertical_group_by: [103], visible_fields: [101, 102, 103, 104, 106] }),
    v(2, 'Backlog', 'table', { visible_fields: [101, 102, 103, 104, 105, 106, 107, 108] }),
    v(3, 'Issues only', 'table', { filter: 'is:issue', visible_fields: [101, 103, 106, 102] }),
  ];
}

const L = {
  bug: { id: 1, name: 'bug', color: 'd73a4a' },
  enh: { id: 2, name: 'enhancement', color: 'a2eeef' },
  web: { id: 3, name: 'area: web', color: 'fbca04' },
  api: { id: 4, name: 'area: api', color: '1d76db' },
  docs: { id: 5, name: 'documentation', color: '0075ca' },
} satisfies Record<string, ItemLabel>;

interface Seed {
  id: number;
  type: 'Issue' | 'PullRequest' | 'DraftIssue';
  number?: number;
  title: string;
  state?: 'open' | 'closed';
  merged?: boolean;
  status?: string;
  priority?: string;
  assignees?: SimpleUser[];
  labels?: ItemLabel[];
  estimate?: number;
  date?: string;
}

const SEEDS: Seed[] = [
  { id: 1, type: 'Issue', number: 42, title: 'Squash merge timeline event points at the head commit', status: 'st_prog', priority: 'pr_p0', assignees: [PEOPLE.bob], labels: [L.bug, L.api], estimate: 3, date: '2026-12-12' },
  { id: 2, type: 'PullRequest', number: 57, title: 'Port the issues list on Primer React', status: 'st_review', priority: 'pr_p1', assignees: [PEOPLE.dana, PEOPLE.alice], labels: [L.web], estimate: 5 },
  { id: 3, type: 'Issue', number: 41, title: 'Render issue comment bodies with the markdown pipeline', status: 'st_todo', priority: 'pr_p1', assignees: [PEOPLE.dana], labels: [L.enh, L.web], estimate: 2, date: '2026-12-20' },
  { id: 4, type: 'DraftIssue', title: 'Decide on the projects REST surface for repositories', status: 'st_todo', priority: 'pr_p2' },
  { id: 5, type: 'Issue', number: 39, title: 'Rate limit headers missing on 304 responses', status: 'st_done', state: 'closed', priority: 'pr_p0', assignees: [PEOPLE.alice], labels: [L.bug, L.api], estimate: 1 },
  { id: 6, type: 'PullRequest', number: 55, title: 'Mount the actions routes in gitvault-server', status: 'st_done', state: 'closed', merged: true, assignees: [PEOPLE.bob], labels: [L.api], estimate: 3 },
  { id: 7, type: 'Issue', number: 38, title: 'Document the /repos/{owner}/{repo} rewrite', status: 'st_prog', priority: 'pr_p2', assignees: [PEOPLE.eli], labels: [L.docs], estimate: 1, date: '2026-12-09' },
  { id: 8, type: 'Issue', number: 33, title: 'Slow issue search on repositories with 50k issues', priority: 'pr_p1', labels: [L.api] },
  { id: 9, type: 'Issue', number: 29, title: 'Show sub-issue progress in the issue list', status: 'st_todo', assignees: [PEOPLE.eli, PEOPLE.dana, PEOPLE.bob], labels: [L.enh, L.web], estimate: 8 },
  { id: 10, type: 'DraftIssue', title: 'Write the migration guide for self-hosted runners', status: 'st_prog' },
];

/** All items of a project with every field value filled; `listItems` picks the requested fields. */
export function itemsFor(owner: string, repo: string, projectUrl: string): ProjectItem[] {
  const fields = fieldsFor(projectUrl);
  return SEEDS.map((s) => {
    const content =
      s.type === 'DraftIssue'
        ? { id: 9000 + s.id, title: s.title, body: '', user: PEOPLE.alice }
        : {
            id: 8000 + s.id,
            number: s.number,
            title: s.title,
            state: s.state ?? 'open',
            state_reason: s.state === 'closed' ? 'completed' : null,
            merged_at: s.merged ? '2026-11-28T10:00:00Z' : null,
            html_url: `http://127.0.0.1:8080/${owner}/${repo}/${s.type === 'PullRequest' ? 'pull' : 'issues'}/${s.number}`,
            repository_url: `http://127.0.0.1:8080/repos/${owner}/${repo}`,
            user: PEOPLE.alice,
          };
    const isDraft = s.type === 'DraftIssue';
    const values: Record<number, unknown> = {
      101: raw(s.title),
      102: s.assignees ?? [],
      103: STATUS.find((o) => o.id === s.status) ?? null,
      104: isDraft ? null : (s.labels ?? []),
      105: isDraft ? null : { id: 1, name: repo, full_name: `${owner}/${repo}` },
      106: PRIORITY.find((o) => o.id === s.priority) ?? null,
      107: s.estimate ?? null,
      108: s.date ?? null,
    };
    return {
      id: 7000 + s.id,
      node_id: `PVTI_mock${s.id}`,
      project_url: projectUrl,
      content,
      content_type: s.type,
      creator: PEOPLE.alice,
      created_at: '2026-11-01T10:00:00Z',
      updated_at: '2026-12-01T10:00:00Z',
      archived_at: null,
      item_url: `${projectUrl}/items/${7000 + s.id}`,
      fields: fields.map((f) => ({ id: f.id, name: f.name, data_type: f.data_type, value: values[f.id] ?? null })),
    };
  });
}
