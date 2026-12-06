import { describe, expect, test } from 'vitest';
import {
  NO_VALUE_GROUP,
  boardGroupField,
  defaultViews,
  fieldValueText,
  filterProjects,
  formatDate,
  groupItemsByField,
  itemRepo,
  itemState,
  itemTitle,
  projectsBase,
  sortItems,
  visibleFieldsFor,
  type ProjectItem,
  type ProjectV2,
} from './projects';
import { fieldsFor, itemsFor, projectsFor, viewsFor } from './mocks/repo-tabs/projects-fixtures';

const owner = { login: 'dev', id: 1, type: 'User' };
const projects: ProjectV2[] = projectsFor(owner);
const fields = fieldsFor('');
const items: ProjectItem[] = itemsFor('dev', 'hello', '');
const status = fields.find((f) => f.name === 'Status')!;

describe('repository projects list', () => {
  test('filters open/closed and templates and counts both states', () => {
    const open = filterProjects(projects, { state: 'open', query: '', sort: 'updated-desc', templates: false });
    expect(open.projects.map((p) => p.number)).toEqual([1, 2, 3]);
    expect([open.openCount, open.closedCount]).toEqual([3, 1]);
    const closed = filterProjects(projects, { state: 'closed', query: '', sort: 'updated-desc', templates: false });
    expect(closed.projects.map((p) => p.number)).toEqual([4]);
    const templates = filterProjects(projects, { state: 'open', query: '', sort: 'updated-desc', templates: true });
    expect(templates.projects.map((p) => p.number)).toEqual([5]);
  });

  test('matches every search term against title and short description, case-insensitively', () => {
    const r = filterProjects(projects, { state: 'open', query: '  PRIMER  page ', sort: 'updated-desc', templates: false });
    expect(r.projects.map((p) => p.title)).toEqual(['Web frontend parity']);
    expect([r.openCount, r.closedCount]).toEqual([1, 0]);
  });

  test('sorts like the legacy sort menu', () => {
    const q = (sort: Parameters<typeof filterProjects>[1]['sort']) =>
      filterProjects(projects, { state: 'open', query: '', sort, templates: false }).projects.map((p) => p.number);
    expect(q('updated-desc')).toEqual([1, 2, 3]);
    expect(q('updated-asc')).toEqual([3, 2, 1]);
    expect(q('created-desc')).toEqual([2, 3, 1]);
    expect(q('created-asc')).toEqual([1, 3, 2]);
    expect(q('title-asc')).toEqual([3, 1, 2]);
  });
});

describe('board grouping', () => {
  test('one column per option in option order, "No Status" first only when it has items', () => {
    const cols = groupItemsByField(items, status);
    expect(cols.map((c) => c.name)).toEqual(['No Status', 'Todo', 'In progress', 'In review', 'Done']);
    expect(cols[0]!.id).toBe(NO_VALUE_GROUP);
    expect(cols.map((c) => c.items.length)).toEqual([1, 3, 3, 1, 2]);
    expect(cols.reduce((n, c) => n + c.items.length, 0)).toBe(items.length);
    const withStatus = items.filter((i) => i.fields.find((f) => f.id === status.id)?.value);
    expect(groupItemsByField(withStatus, status).map((c) => c.name)).toEqual(['Todo', 'In progress', 'In review', 'Done']);
  });

  test('accepts a bare option id as value and keeps item order', () => {
    const it = (id: number, v: unknown): ProjectItem => ({ ...items[0]!, id, fields: [{ id: status.id, name: 'Status', data_type: 'single_select', value: v }] });
    const cols = groupItemsByField([it(1, 'st_done'), it(2, { id: 'st_done' }), it(3, 'unknown')], status);
    expect(cols.find((c) => c.name === 'Done')!.items.map((i) => i.id)).toEqual([1, 2]);
    expect(cols[0]!.items.map((i) => i.id)).toEqual([3]);
  });

  test('picks the group field from the view, then Status, then the first single select', () => {
    const views = viewsFor('', '');
    expect(boardGroupField(fields, views[0]!)?.name).toBe('Status');
    expect(boardGroupField(fields, { ...views[0]!, vertical_group_by: [106] })?.name).toBe('Priority');
    expect(boardGroupField(fields.filter((f) => f.name !== 'Status'), null)?.name).toBe('Priority');
    expect(boardGroupField(fields.filter((f) => f.data_type !== 'single_select'), null)).toBeUndefined();
  });

  test('synthesised views: a table, plus a board when a Status field exists', () => {
    expect(defaultViews(fields).map((v) => [v.layout, v.vertical_group_by])).toEqual([
      ['table', []],
      ['board', [status.id]],
    ]);
    expect(defaultViews(fields.filter((f) => f.data_type !== 'single_select')).map((v) => v.layout)).toEqual(['table']);
  });

  test('visible fields keep Title first', () => {
    const views = viewsFor('', '');
    expect(visibleFieldsFor(views[2]!, fields).map((f) => f.name)).toEqual(['Title', 'Status', 'Priority', 'Assignees']);
    expect(visibleFieldsFor({ ...views[2]!, visible_fields: [103] }, fields).map((f) => f.name)).toEqual(['Title', 'Status']);
    expect(visibleFieldsFor(null, fields)).toHaveLength(fields.length);
  });
});

describe('field values', () => {
  test('formats every value type as text', () => {
    expect(fieldValueText({ raw: 'a <b>', html: 'a &lt;b&gt;' }, 'text')).toBe('a <b>');
    expect(fieldValueText(1234.5, 'number')).toBe('1,234.5');
    expect(fieldValueText('2026-12-09', 'date')).toBe('Dec 9, 2026');
    expect(fieldValueText({ id: 'x', name: { raw: 'Done', html: 'Done' }, description: { raw: '', html: '' }, color: 'BLUE' }, 'single_select')).toBe('Done');
    expect(fieldValueText({ id: 'i', start_date: '2026-12-01', duration: 14, title: { raw: 'Sprint 3', html: '' } }, 'iteration')).toBe('Sprint 3');
    expect(fieldValueText({ id: 1, number: 2, title: 'v1.0' }, 'milestone')).toBe('v1.0');
    expect(fieldValueText({ id: 1, name: 'hello', full_name: 'dev/hello' }, 'repository')).toBe('hello');
    expect(fieldValueText([{ login: 'a', id: 1 }, { login: 'b', id: 2 }], 'assignees')).toBe('a, b');
    expect(fieldValueText([{ id: 1, name: 'bug', color: 'f00' }], 'labels')).toBe('bug');
    expect(fieldValueText(null, 'text')).toBe('');
    expect(fieldValueText({}, 'unknown_type')).toBe('');
  });

  test('formatDate keeps unparsable input and uses UTC days', () => {
    expect(formatDate('2026-01-05')).toBe('Jan 5, 2026');
    expect(formatDate('2026-01-05T23:30:00Z')).toBe('Jan 5, 2026');
    expect(formatDate('soon')).toBe('soon');
  });

  test('item title, repository and state', () => {
    const pr = items.find((i) => i.content_type === 'PullRequest' && i.content?.merged_at)!;
    expect(itemState(pr)).toBe('pr-merged');
    expect(itemRepo(pr)).toEqual({ owner: 'dev', name: 'hello' });
    const draft = items.find((i) => i.content_type === 'DraftIssue')!;
    expect(itemState(draft)).toBe('draft');
    expect(itemRepo(draft)).toBeNull();
    expect(itemTitle(draft)).toBe('Decide on the projects REST surface for repositories');
    const noRepoField = { ...pr, fields: [] };
    expect(itemRepo(noRepoField)).toEqual({ owner: 'dev', name: 'hello' });
    expect(itemState({ ...pr, content_type: 'RedactedItem', content: null })).toBe('redacted');
    expect(itemState({ ...pr, content: { ...pr.content!, merged_at: null, state: 'open', draft: true } })).toBe('pr-draft');
    const closedIssue = items.find((i) => i.content_type === 'Issue' && i.content?.state === 'closed')!;
    expect(itemState(closedIssue)).toBe('issue-completed');
    expect(itemState({ ...closedIssue, content: { ...closedIssue.content!, state_reason: 'not_planned' } })).toBe('issue-not-planned');
  });

  test('sortItems orders options by option order, numbers numerically, empty values last', () => {
    const byStatus = sortItems(items, status, 'asc').map((i) => fieldValueText(i.fields.find((f) => f.id === status.id)?.value, 'single_select'));
    expect(byStatus).toEqual(['Todo', 'Todo', 'Todo', 'In progress', 'In progress', 'In progress', 'In review', 'Done', 'Done', '']);
    const estimate = fields.find((f) => f.name === 'Estimate')!;
    const est = sortItems(items, estimate, 'desc').map((i) => i.fields.find((f) => f.id === estimate.id)?.value);
    expect(est.slice(0, 3)).toEqual([8, 5, 3]);
    expect(est.at(-1)).toBeNull();
    const title = fields.find((f) => f.data_type === 'title')!;
    expect(itemTitle(sortItems(items, title, 'asc')[0]!)).toBe('Decide on the projects REST surface for repositories');
    expect(sortItems(items, undefined, 'asc')).toBe(items);
  });

  test('projectsBase picks orgs or users', () => {
    expect(projectsBase('acme', 'Organization')).toBe('/orgs/acme/projectsV2');
    expect(projectsBase('a b', 'User')).toBe('/users/a%20b/projectsV2');
    expect(projectsBase('x')).toBe('/users/x/projectsV2');
  });
});
