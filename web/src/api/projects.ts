/**
 * Typed client for the Projects (v2) endpoints (crates/api/gitvault-api-projects,
 * legacy `app/api/projects_v2.rb` with `serializer/projects_v2_dependency.rb`).
 *
 * Projects belong to a user or an organisation: `{base}` is
 * `/users/{login}/projectsV2` or `/orgs/{login}/projectsV2`. The crate serves
 * GET `{base}`, `{base}/{n}`, `/fields`, `/items`, `/views/{v}/items` and
 * PATCH `/items/{id}`; it is not mounted by gitvault-server yet.
 *
 * Not served by any crate (mocked in dev, see api/mocks/repo-tabs/projects.ts):
 * the repository's linked projects (`GET /repos/{o}/{r}/projectsV2`, legacy web
 * route `/{o}/{r}/projects`), unlinking (`DELETE /repos/{o}/{r}/projectsV2/{id}`)
 * and the view list (`GET {base}/{n}/views`; the crate only creates views).
 *
 * Also holds the pure helpers the project pages use (list filter/sort, board
 * grouping, field value formatting) so they can be unit tested.
 */
import type { Client } from './client';
import { qs, request, seg } from './http';
import type { SimpleUser } from './issues';

/** `{raw, html}` text the serializer returns for titles and option names. Only `raw` is rendered. */
export interface RawHtml {
  raw: string;
  html: string;
}

/** `projects_v2_hash`. */
export interface ProjectV2 {
  id: number;
  node_id: string;
  owner: SimpleUser | null;
  creator: SimpleUser | null;
  title: string | null;
  description: string | null;
  public: boolean;
  closed_at: string | null;
  created_at: string | null;
  updated_at: string | null;
  number: number;
  short_description: string | null;
  deleted_at: string | null;
  deleted_by: SimpleUser | null;
  state: 'open' | 'closed' | string;
  latest_status_update: unknown;
  is_template: boolean;
}

export type FieldDataType =
  | 'assignees'
  | 'labels'
  | 'milestone'
  | 'repository'
  | 'title'
  | 'linked_pull_requests'
  | 'reviewers'
  | 'tracks'
  | 'tracked_by'
  | 'issue_type'
  | 'parent_issue'
  | 'sub_issues_progress'
  | 'created'
  | 'updated'
  | 'closed'
  | 'text'
  | 'single_select'
  | 'number'
  | 'date'
  | 'iteration'
  | 'multi_select';

/** Named colours of single-select options (legacy `use-named-color`). */
export type OptionColor = 'GRAY' | 'BLUE' | 'GREEN' | 'YELLOW' | 'ORANGE' | 'RED' | 'PINK' | 'PURPLE';

/** `projects_v2_select_option_field_value_hash`. */
export interface SelectOption {
  id: string;
  name: RawHtml;
  description: RawHtml;
  color: OptionColor | string;
}

export interface IterationValue {
  id: string;
  start_date: string;
  duration: number;
  title: RawHtml;
  completed?: boolean;
}

/** `projects_v2_fields_hash`. */
export interface ProjectField {
  id: number;
  name: string;
  data_type: FieldDataType | string;
  created_at: string | null;
  updated_at: string | null;
  node_id: string;
  project_url: string;
  options?: SelectOption[];
  configuration?: { start_day: number | null; duration: number | null; iterations: IterationValue[] };
}

/** `projects_v2_view_hash`. */
export interface ProjectView {
  id: number;
  number: number;
  name: string;
  layout: 'table' | 'board' | 'roadmap' | 'list' | string;
  node_id: string;
  project_url: string;
  html_url: string;
  filter: string | null;
  visible_fields: number[];
  sort_by: Array<[number, 'asc' | 'desc']>;
  group_by: number[];
  vertical_group_by: number[];
}

export interface ItemLabel {
  id: number;
  name: string;
  color: string;
  description?: string | null;
}

export interface ItemRepository {
  id: number;
  name: string;
  full_name: string;
  html_url?: string;
}

export interface ItemMilestone {
  id: number;
  number: number;
  title: string;
  due_on?: string | null;
}

/** Issue / pull request / draft content (`get_content_hash_for_item`). Only the fields we render. */
export interface ItemContent {
  id: number;
  number?: number;
  title: string;
  state?: 'open' | 'closed';
  state_reason?: string | null;
  draft?: boolean;
  merged_at?: string | null;
  html_url?: string;
  repository_url?: string;
  user?: SimpleUser | null;
  body?: string | null;
}

/** One entry of `fields` in `projects_item_hash`; `value` depends on `data_type`. */
export interface ItemFieldValue {
  id: number;
  name: string;
  data_type: FieldDataType | string;
  value: unknown;
}

export type ItemContentType = 'Issue' | 'PullRequest' | 'DraftIssue' | 'RedactedItem';

/** `projects_item_hash`. */
export interface ProjectItem {
  id: number;
  node_id: string;
  project_url: string;
  content: ItemContent | null;
  content_type: ItemContentType | string;
  creator: SimpleUser | null;
  created_at: string | null;
  updated_at: string | null;
  archived_at: string | null;
  item_url: string;
  fields: ItemFieldValue[];
}

// ---- requests -----------------------------------------------------------

export type OwnerKind = 'users' | 'orgs';

/** `{base}` for an owner: `/orgs/{login}/projectsV2` for organisations, `/users/{login}/projectsV2` otherwise. */
export const projectsBase = (ownerLogin: string, ownerType?: string): string =>
  `/${ownerType === 'Organization' ? 'orgs' : 'users'}/${seg(ownerLogin)}/projectsV2`;

/** Projects linked to a repository (not served yet; mocked). */
export async function listRepoProjects(api: Client, owner: string, repo: string): Promise<ProjectV2[]> {
  return api.get<ProjectV2[]>(`/repos/${seg(owner)}/${seg(repo)}/projectsV2${qs({ per_page: 100 })}`);
}

/** Unlink a project from a repository (not served yet; mocked). */
export async function unlinkRepoProject(api: Client, owner: string, repo: string, projectId: number): Promise<void> {
  await request(api, 'DELETE', `/repos/${seg(owner)}/${seg(repo)}/projectsV2/${projectId}`);
}

export const getProject = (api: Client, base: string, number: number): Promise<ProjectV2> => api.get(`${base}/${number}`);

export const listFields = (api: Client, base: string, number: number): Promise<ProjectField[]> =>
  api.get(`${base}/${number}/fields${qs({ per_page: 50 })}`);

/** Views of a project. Not served by the crate; on 404 the page falls back to `defaultViews`. */
export const listViews = (api: Client, base: string, number: number): Promise<ProjectView[]> => api.get(`${base}/${number}/views`);

/** Items with the values of `fieldIds` (the crate returns only Title when no field is asked for). */
export const listItems = (api: Client, base: string, number: number, fieldIds: number[], q = ''): Promise<ProjectItem[]> =>
  api.get(`${base}/${number}/items${qs({ per_page: 100, fields: fieldIds.join(','), q })}`);

/** Items of a saved view (its saved filter applied server-side). */
export const listViewItems = (api: Client, base: string, number: number, view: number, fieldIds: number[]): Promise<ProjectItem[]> =>
  api.get(`${base}/${number}/views/${view}/items${qs({ per_page: 100, fields: fieldIds.join(',') })}`);

/** Set one field value of an item (`PATCH {base}/{n}/items/{id}` with `{fields: [{id, value}]}`). */
export async function updateItemField(api: Client, base: string, number: number, itemId: number, fieldId: number, value: unknown): Promise<ProjectItem> {
  const r = await request<ProjectItem>(api, 'PATCH', `${base}/${number}/items/${itemId}`, { fields: [{ id: fieldId, value }] });
  return r.data;
}

// ---- repository projects list helpers -----------------------------------

/** Legacy `PROJECT_SORT_OPTIONS` values (repository-projects/project-sort-options.ts). */
export type ProjectSortValue = 'updated-desc' | 'created-desc' | 'created-asc' | 'updated-asc' | 'title-asc';

export interface ProjectListQuery {
  state: 'open' | 'closed';
  query: string;
  sort: ProjectSortValue;
  templates: boolean;
}

const time = (s: string | null | undefined) => (s ? Date.parse(s) : 0);

/** The rows and open/closed counts the repository Projects page shows (legacy server-side `MemexProjectQuery`). */
export function filterProjects(all: ProjectV2[], q: ProjectListQuery): { projects: ProjectV2[]; openCount: number; closedCount: number } {
  const terms = q.query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const matching = all.filter(
    (p) => p.is_template === q.templates && terms.every((t) => `${p.title ?? ''} ${p.short_description ?? ''}`.toLowerCase().includes(t)),
  );
  const isClosed = (p: ProjectV2) => p.state === 'closed' || !!p.closed_at;
  const openCount = matching.filter((p) => !isClosed(p)).length;
  const projects = sortProjects(
    matching.filter((p) => (q.state === 'closed' ? isClosed(p) : !isClosed(p))),
    q.sort,
  );
  return { projects, openCount, closedCount: matching.length - openCount };
}

export function sortProjects(rows: ProjectV2[], sort: ProjectSortValue): ProjectV2[] {
  const out = [...rows];
  const byTitle = (a: ProjectV2, b: ProjectV2) => (a.title ?? '').localeCompare(b.title ?? '', undefined, { sensitivity: 'base' });
  switch (sort) {
    case 'title-asc':
      return out.sort((a, b) => byTitle(a, b) || a.number - b.number);
    case 'created-desc':
      return out.sort((a, b) => time(b.created_at) - time(a.created_at) || b.number - a.number);
    case 'created-asc':
      return out.sort((a, b) => time(a.created_at) - time(b.created_at) || a.number - b.number);
    case 'updated-asc':
      return out.sort((a, b) => time(a.updated_at) - time(b.updated_at) || a.number - b.number);
    case 'updated-desc':
    default:
      return out.sort((a, b) => time(b.updated_at) - time(a.updated_at) || b.number - a.number);
  }
}

// ---- project view helpers -----------------------------------------------

/** Views to show when the server has no view list: one table, plus a board when there is a Status field. */
export function defaultViews(fields: ProjectField[]): ProjectView[] {
  const base = { node_id: '', project_url: '', html_url: '', filter: null, visible_fields: [], sort_by: [], group_by: [] };
  const views: ProjectView[] = [{ ...base, id: 1, number: 1, name: 'View 1', layout: 'table', vertical_group_by: [] }];
  const status = boardGroupField(fields, null);
  if (status) views.push({ ...base, id: 2, number: 2, name: 'Board', layout: 'board', vertical_group_by: [status.id] });
  return views;
}

/** Field ids shown by a view, in order: the saved `visible_fields`, else every field (Title first). */
export function visibleFieldsFor(view: ProjectView | null, fields: ProjectField[]): ProjectField[] {
  const title = fields.find((f) => f.data_type === 'title');
  if (view && view.visible_fields.length) {
    const picked = view.visible_fields.map((id) => fields.find((f) => f.id === id)).filter((f): f is ProjectField => !!f);
    return title && !picked.includes(title) ? [title, ...picked] : picked;
  }
  return title ? [title, ...fields.filter((f) => f !== title)] : fields;
}

/** The single-select field a board groups by: `vertical_group_by`, else the field named Status, else the first single select. */
export function boardGroupField(fields: ProjectField[], view: ProjectView | null): ProjectField | undefined {
  const singles = fields.filter((f) => f.data_type === 'single_select');
  const saved = view?.vertical_group_by[0];
  return (
    (saved !== undefined ? singles.find((f) => f.id === saved) : undefined) ??
    singles.find((f) => f.name.toLowerCase() === 'status') ??
    singles[0]
  );
}

/** Legacy `MissingVerticalGroupId`. */
export const NO_VALUE_GROUP = '__no_vertical_group';

export interface BoardColumn {
  id: string;
  name: string;
  color?: string;
  description?: string;
  items: ProjectItem[];
}

export const fieldValue = (item: ProjectItem, fieldId: number): unknown => item.fields.find((f) => f.id === fieldId)?.value ?? null;

/**
 * Board columns for `field` (memex `groupedItems.allItemsByVerticalGroup`): the "No {field}" column
 * first, but only when it has items, then one column per option in option order. Items keep their order.
 */
export function groupItemsByField(items: ProjectItem[], field: ProjectField): BoardColumn[] {
  const options = field.options ?? [];
  const cols: BoardColumn[] = options.map((o) => ({ id: o.id, name: o.name.raw, color: o.color, description: o.description.raw, items: [] }));
  const none: BoardColumn = { id: NO_VALUE_GROUP, name: `No ${field.name}`, items: [] };
  for (const item of items) {
    const v = fieldValue(item, field.id) as SelectOption | string | null;
    const id = typeof v === 'string' ? v : v?.id;
    const col = id ? cols.find((c) => c.id === id) : undefined;
    (col ?? none).items.push(item);
  }
  return none.items.length ? [none, ...cols] : cols;
}

const DATE_FMT: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric', year: 'numeric', timeZone: 'UTC' };

/** `YYYY-MM-DD` or an ISO time as the memex date renderer shows it (`Jan 5, 2026`, UTC). */
export function formatDate(s: string): string {
  const d = new Date(/^\d{4}-\d{2}-\d{2}$/.test(s) ? `${s}T00:00:00Z` : s);
  return Number.isNaN(d.getTime()) ? s : d.toLocaleDateString('en-US', DATE_FMT);
}

/** Plain text of a field value for table cells, tooltips and sorting; '' when empty. */
export function fieldValueText(value: unknown, dataType: string): string {
  if (value === null || value === undefined) return '';
  switch (dataType) {
    case 'title':
    case 'text':
      return typeof value === 'string' ? value : ((value as RawHtml).raw ?? '');
    case 'number':
      return typeof value === 'number' ? value.toLocaleString('en-US', { maximumFractionDigits: 2 }) : String(value);
    case 'date':
    case 'created':
    case 'updated':
    case 'closed':
      return typeof value === 'string' ? formatDate(value) : '';
    case 'single_select':
      return (value as SelectOption).name?.raw ?? '';
    case 'iteration':
      return (value as IterationValue).title?.raw ?? '';
    case 'milestone':
      return (value as ItemMilestone).title ?? '';
    case 'repository':
      return (value as ItemRepository).name ?? '';
    case 'assignees':
    case 'reviewers':
      return Array.isArray(value) ? value.map((u: SimpleUser) => u.login).join(', ') : '';
    case 'labels':
      return Array.isArray(value) ? value.map((l: ItemLabel) => l.name).join(', ') : '';
    default:
      return typeof value === 'string' || typeof value === 'number' ? String(value) : '';
  }
}

/** Title of an item: the Title field, else its content's title. */
export function itemTitle(item: ProjectItem): string {
  const t = item.fields.find((f) => f.data_type === 'title');
  return fieldValueText(t?.value, 'title') || item.content?.title || '';
}

/** `owner/repo` of an issue or pull request item, from its Repository value or `repository_url`. */
export function itemRepo(item: ProjectItem): { owner: string; name: string } | null {
  const repo = item.fields.find((f) => f.data_type === 'repository')?.value as ItemRepository | null | undefined;
  const full = repo?.full_name ?? /\/repos\/([^/]+\/[^/]+)$/.exec(item.content?.repository_url ?? '')?.[1];
  if (!full) return null;
  const [owner = '', name = ''] = full.split('/');
  return { owner, name };
}

/** Client-side sort of items by one field (table column menu): options in option order, numbers numerically, text otherwise; empty values last. */
export function sortItems(items: ProjectItem[], field: ProjectField | undefined, direction: 'asc' | 'desc'): ProjectItem[] {
  if (!field) return items;
  const key = (i: ProjectItem): string | number | null => {
    if (field.data_type === 'title') return itemTitle(i) || null;
    const v = fieldValue(i, field.id);
    if (field.data_type === 'number') return typeof v === 'number' ? v : null;
    if (field.data_type === 'single_select') {
      const idx = (field.options ?? []).findIndex((o) => o.id === (v as SelectOption | null)?.id);
      return idx < 0 ? null : idx;
    }
    if (field.data_type === 'date') return typeof v === 'string' ? v : null;
    return fieldValueText(v, field.data_type) || null;
  };
  const dir = direction === 'asc' ? 1 : -1;
  return [...items].sort((a, b) => {
    const ka = key(a);
    const kb = key(b);
    if (ka === null && kb === null) return 0;
    if (ka === null) return 1;
    if (kb === null) return -1;
    if (typeof ka === 'number' && typeof kb === 'number') return (ka - kb) * dir;
    return String(ka).localeCompare(String(kb), undefined, { sensitivity: 'base', numeric: true }) * dir;
  });
}

/** Icon state of an item for the legacy issue/PR state icons. */
export function itemState(item: ProjectItem): 'draft' | 'issue-open' | 'issue-completed' | 'issue-not-planned' | 'pr-open' | 'pr-draft' | 'pr-merged' | 'pr-closed' | 'redacted' {
  const c = item.content;
  if (item.content_type === 'DraftIssue') return 'draft';
  if (item.content_type === 'RedactedItem' || !c) return 'redacted';
  if (item.content_type === 'PullRequest') {
    if (c.merged_at) return 'pr-merged';
    if (c.state === 'closed') return 'pr-closed';
    return c.draft ? 'pr-draft' : 'pr-open';
  }
  if (c.state === 'closed') return c.state_reason === 'not_planned' ? 'issue-not-planned' : 'issue-completed';
  return 'issue-open';
}
