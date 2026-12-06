/**
 * Typed client for the issue, label, milestone, assignee, comment and
 * timeline endpoints (crates/api/gitvault-api-issues, gitvault-api-timeline).
 * Shapes follow the legacy REST serializers (`app/api/serializer/
 * issues_dependency.rb`, `user_dependency.rb`); fields the Rust serializers
 * may still return as `null` (timestamps, counters) are typed nullable.
 */
import type { Client } from './client';
import { countItems, getPage, qs, repoBase, request, type Page, type Query } from './http';

/** `simple_user_hash`. Some serializers trim it to identity fields only. */
export interface SimpleUser {
  login: string;
  id: number;
  node_id?: string;
  avatar_url?: string;
  url?: string;
  html_url?: string;
  type?: 'User' | 'Bot' | 'Organization' | string;
  site_admin?: boolean;
}

export interface Label {
  id: number;
  node_id: string;
  url: string;
  name: string;
  /** Six hex digits, no `#`. */
  color: string;
  default: boolean;
  description: string | null;
}

export interface Milestone {
  url: string;
  html_url: string;
  labels_url: string;
  id: number;
  node_id: string;
  number: number;
  title: string;
  description: string | null;
  creator: SimpleUser | null;
  open_issues: number;
  closed_issues: number;
  state: 'open' | 'closed';
  created_at: string | null;
  updated_at: string | null;
  due_on: string | null;
  closed_at: string | null;
}

export interface Reactions {
  url: string;
  total_count: number;
  '+1': number;
  '-1': number;
  laugh: number;
  hooray: number;
  confused: number;
  heart: number;
  rocket: number;
  eyes: number;
}

export type IssueState = 'open' | 'closed';
export type StateReason = 'completed' | 'not_planned' | 'reopened' | 'duplicate' | null;
export type AuthorAssociation =
  | 'OWNER'
  | 'MEMBER'
  | 'COLLABORATOR'
  | 'CONTRIBUTOR'
  | 'FIRST_TIME_CONTRIBUTOR'
  | 'FIRST_TIMER'
  | 'MANNEQUIN'
  | 'NONE';

export interface Issue {
  url: string;
  repository_url: string;
  html_url: string;
  id: number;
  node_id: string;
  number: number;
  title: string;
  user: SimpleUser | null;
  labels: Label[];
  state: IssueState;
  locked: boolean;
  assignees: SimpleUser[];
  assignee: SimpleUser | null;
  milestone: Milestone | null;
  comments: number;
  created_at: string | null;
  updated_at: string | null;
  closed_at: string | null;
  author_association: AuthorAssociation | string;
  active_lock_reason: string | null;
  draft?: boolean;
  sub_issues_summary?: { total: number; completed: number; percent_completed: number };
  pull_request?: { url: string; html_url: string; diff_url: string; patch_url: string; merged_at: string | null };
  body: string | null;
  closed_by?: SimpleUser | null;
  reactions: Reactions;
  timeline_url: string;
  state_reason: StateReason;
}

export interface IssueComment {
  url: string;
  html_url: string;
  issue_url: string;
  id: number;
  node_id: string;
  user: SimpleUser | null;
  created_at: string;
  updated_at: string;
  body: string;
  author_association: AuthorAssociation | string;
  reactions?: Reactions;
  minimized?: { reason: string | null } | null;
}

/** Fields shared by every `issue_event_hash`. */
interface EventBase {
  id: number;
  node_id: string;
  url: string;
  actor: SimpleUser | null;
  commit_id: string | null;
  commit_url: string | null;
  created_at: string;
}

export type IssueEvent =
  | (EventBase & { event: 'labeled' | 'unlabeled'; label: { name: string | null; color: string | null } })
  | (EventBase & { event: 'assigned' | 'unassigned'; assignee: SimpleUser | null; assigner?: SimpleUser | null })
  | (EventBase & { event: 'closed' | 'reopened'; state_reason: string | null })
  | (EventBase & { event: 'milestoned' | 'demilestoned'; milestone: { title: string | null } })
  | (EventBase & { event: 'renamed'; rename: { from: string | null; to: string | null } })
  | (EventBase & { event: 'locked'; lock_reason: string | null })
  | (EventBase & {
      event: 'review_requested' | 'review_request_removed';
      review_requester: SimpleUser | null;
      requested_reviewer?: SimpleUser | null;
      requested_team?: { name: string; slug: string } | null;
    })
  | (EventBase & {
      event: 'review_dismissed';
      dismissed_review: { state: string; review_id: number; dismissal_message: string | null; dismissal_commit_id?: string };
    })
  | (EventBase & {
      event:
        | 'referenced'
        | 'merged'
        | 'mentioned'
        | 'subscribed'
        | 'unsubscribed'
        | 'unlocked'
        | 'head_ref_deleted'
        | 'head_ref_restored'
        | 'head_ref_force_pushed'
        | 'base_ref_changed'
        | 'ready_for_review'
        | 'convert_to_draft'
        | 'pinned'
        | 'unpinned'
        | 'comment_deleted'
        | 'transferred';
    });

/** A timeline comment: `issue_comment_hash` plus `event: "commented"` and `actor`. */
export type TimelineComment = IssueComment & { event: 'commented'; actor: SimpleUser | null };

/** `issues/list-events-for-timeline`. Unknown event names are kept as `IssueEvent`-shaped records. */
export type TimelineItem = TimelineComment | IssueEvent;

export type IssueSort = 'created' | 'updated' | 'comments';

/** Query parameters of `GET /repos/{owner}/{repo}/issues` (`app/api/issues.rb`). */
export interface IssueListParams {
  state?: 'open' | 'closed' | 'all';
  labels?: string;
  milestone?: string;
  assignee?: string;
  creator?: string;
  mentioned?: string;
  sort?: IssueSort;
  direction?: 'asc' | 'desc';
  since?: string;
  per_page?: number;
  page?: number;
}

export interface IssueUpdate {
  title?: string;
  body?: string | null;
  state?: IssueState;
  state_reason?: StateReason;
  milestone?: number | null;
  labels?: string[];
  assignees?: string[];
}

export interface IssueCreate {
  title: string;
  body?: string;
  labels?: string[];
  assignees?: string[];
  milestone?: number;
}

export const isPullRequestIssue = (i: Issue) => i.pull_request !== undefined;

export function listIssues(c: Client, owner: string, repo: string, p: IssueListParams = {}): Promise<Page<Issue>> {
  return getPage<Issue>(c, `${repoBase(owner, repo)}/issues${qs(p as Query)}`);
}

/** Count of issues matching the filters (`Link: rel="last"` with `per_page=1`). */
export function countIssues(c: Client, owner: string, repo: string, p: IssueListParams = {}): Promise<number> {
  const { page: _page, per_page: _pp, ...rest } = p;
  return countItems(c, `${repoBase(owner, repo)}/issues`, rest as Query);
}

export async function getIssue(c: Client, owner: string, repo: string, number: number): Promise<Issue> {
  return (await request<Issue>(c, 'GET', `${repoBase(owner, repo)}/issues/${number}`)).data;
}

export async function createIssue(c: Client, owner: string, repo: string, body: IssueCreate): Promise<Issue> {
  return (await request<Issue>(c, 'POST', `${repoBase(owner, repo)}/issues`, body)).data;
}

export async function updateIssue(c: Client, owner: string, repo: string, number: number, body: IssueUpdate): Promise<Issue> {
  return (await request<Issue>(c, 'PATCH', `${repoBase(owner, repo)}/issues/${number}`, body)).data;
}

export function listTimeline(c: Client, owner: string, repo: string, number: number, page = 1): Promise<Page<TimelineItem>> {
  return getPage<TimelineItem>(c, `${repoBase(owner, repo)}/issues/${number}/timeline${qs({ per_page: 100, page })}`);
}

/** Every timeline page, following `rel="next"` (bounded to 20 pages). */
export async function listAllTimeline(c: Client, owner: string, repo: string, number: number): Promise<TimelineItem[]> {
  const out: TimelineItem[] = [];
  let page: number | undefined = 1;
  for (let i = 0; page && i < 20; i++) {
    const r: Page<TimelineItem> = await listTimeline(c, owner, repo, number, page);
    out.push(...r.items);
    page = r.links.next;
  }
  return out;
}

export async function createComment(c: Client, owner: string, repo: string, number: number, body: string): Promise<IssueComment> {
  return (await request<IssueComment>(c, 'POST', `${repoBase(owner, repo)}/issues/${number}/comments`, { body })).data;
}

export async function updateComment(c: Client, owner: string, repo: string, id: number, body: string): Promise<IssueComment> {
  return (await request<IssueComment>(c, 'PATCH', `${repoBase(owner, repo)}/issues/comments/${id}`, { body })).data;
}

export async function listLabels(c: Client, owner: string, repo: string): Promise<Label[]> {
  return (await getPage<Label>(c, `${repoBase(owner, repo)}/labels${qs({ per_page: 100 })}`)).items;
}

export async function listMilestones(c: Client, owner: string, repo: string, state: 'open' | 'closed' | 'all' = 'open'): Promise<Milestone[]> {
  return (await getPage<Milestone>(c, `${repoBase(owner, repo)}/milestones${qs({ state, per_page: 100 })}`)).items;
}

export async function listAssignees(c: Client, owner: string, repo: string): Promise<SimpleUser[]> {
  return (await getPage<SimpleUser>(c, `${repoBase(owner, repo)}/assignees${qs({ per_page: 100 })}`)).items;
}

// ------------------------------------------------------------- search query

/**
 * The legacy issue index is driven by a search query such as
 * `is:issue state:open label:bug sort:created-desc`. The REST list endpoint
 * takes discrete parameters, so the qualifiers it supports are mapped onto
 * them; the remaining free text is matched against titles on the client.
 */
export interface ParsedQuery {
  params: IssueListParams;
  /** Free-text terms (not qualifiers). */
  text: string;
  /** `is:pr` / `is:issue`, when given. */
  kind?: 'issue' | 'pr';
}

export const SORTS: { key: string; label: string; sort: IssueSort; direction: 'asc' | 'desc' }[] = [
  { key: 'created-desc', label: 'Newest', sort: 'created', direction: 'desc' },
  { key: 'created-asc', label: 'Oldest', sort: 'created', direction: 'asc' },
  { key: 'comments-desc', label: 'Most commented', sort: 'comments', direction: 'desc' },
  { key: 'comments-asc', label: 'Least commented', sort: 'comments', direction: 'asc' },
  { key: 'updated-desc', label: 'Recently updated', sort: 'updated', direction: 'desc' },
  { key: 'updated-asc', label: 'Least recently updated', sort: 'updated', direction: 'asc' },
];

/** Split a query into tokens, keeping `label:"needs triage"` together. */
export function tokenize(q: string): string[] {
  return q.match(/(?:[^\s"]+:"[^"]*"|"[^"]*"|[^\s]+)/g) ?? [];
}

const unquote = (v: string) => v.replace(/^"(.*)"$/, '$1');

export function parseQuery(q: string): ParsedQuery {
  const params: IssueListParams = {};
  const labels: string[] = [];
  const text: string[] = [];
  let kind: ParsedQuery['kind'];
  for (const tok of tokenize(q)) {
    const m = /^(-?)([a-z-]+):(.+)$/i.exec(tok);
    if (!m) {
      text.push(unquote(tok));
      continue;
    }
    const [, neg, key = '', raw = ''] = m;
    const val = unquote(raw);
    if (neg) continue; // negations are not supported by the list endpoint
    switch (key.toLowerCase()) {
      case 'is':
      case 'state':
        if (val === 'open' || val === 'closed') params.state = val;
        else if (val === 'issue') kind = 'issue';
        else if (val === 'pr') kind = 'pr';
        break;
      case 'label':
        labels.push(val);
        break;
      case 'milestone':
        params.milestone = val;
        break;
      case 'assignee':
        params.assignee = val;
        break;
      case 'no':
        if (val === 'assignee') params.assignee = 'none';
        if (val === 'milestone') params.milestone = 'none';
        break;
      case 'author':
        params.creator = val;
        break;
      case 'mentions':
        params.mentioned = val;
        break;
      case 'sort': {
        const s = SORTS.find((x) => x.key === val);
        if (s) {
          params.sort = s.sort;
          params.direction = s.direction;
        }
        break;
      }
      default:
        text.push(tok);
    }
  }
  if (labels.length) params.labels = labels.join(',');
  return { params, text: text.join(' ').trim(), kind };
}

const quote = (v: string) => (/\s/.test(v) ? `"${v}"` : v);

/**
 * Replace (or with `value === null` remove) the `key:` qualifier in a query.
 * For `label`, `add` keeps the existing labels and appends a new one.
 */
export function setQualifier(q: string, key: string, value: string | null, add = false): string {
  const toks = tokenize(q);
  const isKey = (t: string) => t.toLowerCase().startsWith(`${key}:`);
  const kept = add ? toks : toks.filter((t) => !isKey(t));
  if (value !== null) {
    const tok = `${key}:${quote(value)}`;
    if (!kept.includes(tok)) kept.push(tok);
  }
  return kept.join(' ');
}

/** `is:open` / `state:open` (and `is:closed`) handling of the Open/Closed tabs. */
export function setStateQualifier(q: string, state: 'open' | 'closed'): string {
  const toks = tokenize(q).filter((t) => !/^(is|state):(open|closed)$/i.test(t));
  const at = toks.findIndex((t) => /^is:(issue|pr)$/i.test(t));
  toks.splice(at + 1, 0, `state:${state}`);
  return toks.join(' ');
}

export const qualifierValues = (q: string, key: string): string[] =>
  tokenize(q)
    .filter((t) => t.toLowerCase().startsWith(`${key}:`))
    .map((t) => unquote(t.slice(key.length + 1)));
