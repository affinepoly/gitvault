/**
 * Mock routes for the issue endpoints, over the fixtures in fixtures.ts.
 * State is kept in memory so comments, closing and reopening work in dev.
 */
import type { MockResponse, MockRoute } from '../../mock';
import type { Issue, IssueUpdate, TimelineItem } from '../issues';
import { ISSUES, LABELS, MILESTONES, OWNER, REPO, TIMELINES, USERS, makeComment, makeEvent, makeIssue } from './fixtures';

const R = String.raw`^/repos/([^/]+)/([^/]+)`;
const re = (s: string) => new RegExp(`${R}${s}$`);

/** The signed-in mock user. */
export const VIEWER = USERS.affinepoly;

export const issues: Issue[] = ISSUES.map((i) => structuredClone(i));
export const timelines: Record<number, TimelineItem[]> = structuredClone(TIMELINES);
let nextComment = 900;

export const json = (body: unknown, status = 200, headers: Record<string, string> = {}): MockResponse => ({ status, body, headers });
export const notFound = (): MockResponse => json({ message: 'Not Found', documentation_url: 'https://docs.gitvault.com/rest', status: '404' }, 404);

/** Slice a list like the legacy paginator and add the `Link` header. */
export function paginate<T>(items: T[], url: URL, defaultPerPage = 30): MockResponse {
  const perPage = Math.min(100, Math.max(1, Number(url.searchParams.get('per_page') ?? defaultPerPage) || defaultPerPage));
  const page = Math.max(1, Number(url.searchParams.get('page') ?? 1) || 1);
  const last = Math.max(1, Math.ceil(items.length / perPage));
  const link = (p: number, rel: string) => {
    const u = new URL(url.href);
    u.searchParams.set('page', String(p));
    u.searchParams.set('per_page', String(perPage));
    return `<${u.pathname}${u.search}>; rel="${rel}"`;
  };
  const rels: string[] = [];
  if (page > 1) rels.push(link(page - 1, 'prev'), link(1, 'first'));
  if (page < last) rels.push(link(page + 1, 'next'), link(last, 'last'));
  return json(items.slice((page - 1) * perPage, page * perPage), 200, rels.length ? { Link: rels.join(', ') } : {});
}

export const body = <T>(init?: RequestInit): T => JSON.parse(typeof init?.body === 'string' ? init.body : '{}') as T;
export const now = () => new Date().toISOString().replace(/\.\d{3}Z$/, 'Z');

export function filterIssues(all: Issue[], q: URLSearchParams): Issue[] {
  const state = q.get('state') ?? 'open';
  let rows = all.filter((i) => state === 'all' || i.state === state);
  const labels = q.get('labels');
  if (labels) {
    const want = labels.split(',').map((s) => s.trim().toLowerCase());
    rows = rows.filter((i) => want.every((w) => i.labels.some((l) => l.name.toLowerCase() === w)));
  }
  const ms = q.get('milestone');
  if (ms === '*') rows = rows.filter((i) => i.milestone);
  else if (ms === 'none') rows = rows.filter((i) => !i.milestone);
  else if (ms) rows = rows.filter((i) => String(i.milestone?.number) === ms);
  const assignee = q.get('assignee');
  if (assignee === '*') rows = rows.filter((i) => i.assignees.length);
  else if (assignee === 'none') rows = rows.filter((i) => !i.assignees.length);
  else if (assignee) rows = rows.filter((i) => i.assignees.some((a) => a.login.toLowerCase() === assignee.toLowerCase()));
  const creator = q.get('creator');
  if (creator) rows = rows.filter((i) => i.user?.login.toLowerCase() === creator.toLowerCase());
  const sort = q.get('sort') ?? 'created';
  const asc = q.get('direction') === 'asc';
  const key = (i: Issue) => (sort === 'comments' ? i.comments : sort === 'updated' ? Date.parse(i.updated_at ?? '') : i.number);
  rows = [...rows].sort((a, b) => (asc ? key(a) - key(b) : key(b) - key(a)));
  return rows;
}

const find = (n: string) => issues.find((i) => i.number === Number(n));

export const issueMockRoutes: MockRoute[] = [
  { method: 'GET', path: /^\/user$/, handler: () => json({ ...VIEWER, name: 'Affine Poly', email: null }) },
  {
    method: 'GET',
    path: re(''),
    handler: (m) =>
      json({
        id: 1,
        name: m[2],
        full_name: `${m[1]}/${m[2]}`,
        description: 'Self-hosted Git forge',
        private: false,
        default_branch: 'main',
        html_url: `http://127.0.0.1:8080/${m[1]}/${m[2]}`,
        owner: { login: m[1] },
        visibility: 'public',
        has_issues: true,
        // Admin view of the sample repository, so write controls show in mock mode.
        permissions: { admin: true, maintain: true, push: true, triage: true, pull: true },
        open_issues_count: issues.filter((i) => i.state === 'open').length,
      }),
  },
  { method: 'GET', path: re('/issues'), handler: (_m, url) => paginate(filterIssues(issues, url.searchParams), url) },
  {
    method: 'POST',
    path: re('/issues'),
    handler: (_m, _u, init) => {
      const b = body<{ title: string; body?: string; labels?: string[]; assignees?: string[]; milestone?: number }>(init);
      if (!b.title) return json({ message: 'Validation Failed', errors: [{ resource: 'Issue', field: 'title', code: 'missing_field' }] }, 422);
      const number = Math.max(...issues.map((i) => i.number), 100) + 1;
      const issue = makeIssue({ number, title: b.title, user: VIEWER, labels: b.labels, age: 0, body: b.body, milestone: b.milestone });
      issue.assignees = Object.values(USERS).filter((u) => b.assignees?.includes(u.login));
      issues.unshift(issue);
      return json(issue, 201);
    },
  },
  { method: 'GET', path: re(String.raw`/issues/(\d+)`), handler: (m) => (find(m[3] ?? '') ? json(find(m[3] ?? '')) : notFound()) },
  {
    method: 'PATCH',
    path: re(String.raw`/issues/(\d+)`),
    handler: (m, _u, init) => {
      const issue = find(m[3] ?? '');
      if (!issue) return notFound();
      const b = body<IssueUpdate>(init);
      const tl = (timelines[issue.number] ??= []);
      if (b.state && b.state !== issue.state) {
        issue.state = b.state;
        issue.state_reason = b.state === 'closed' ? (b.state_reason ?? 'completed') : 'reopened';
        issue.closed_at = b.state === 'closed' ? now() : null;
        tl.push(makeEvent(b.state === 'closed' ? 'closed' : 'reopened', VIEWER, 0, { state_reason: issue.state_reason }));
      }
      if (b.title !== undefined && b.title !== issue.title) {
        tl.push(makeEvent('renamed', VIEWER, 0, { rename: { from: issue.title, to: b.title } }));
        issue.title = b.title;
      }
      if (b.body !== undefined) issue.body = b.body;
      if (b.labels) {
        const next = LABELS.filter((l) => b.labels?.includes(l.name));
        for (const l of next) if (!issue.labels.some((x) => x.name === l.name)) tl.push(makeEvent('labeled', VIEWER, 0, { label: { name: l.name, color: l.color } }));
        for (const l of issue.labels) if (!next.some((x) => x.name === l.name)) tl.push(makeEvent('unlabeled', VIEWER, 0, { label: { name: l.name, color: l.color } }));
        issue.labels = next;
      }
      if (b.assignees) {
        const next = Object.values(USERS).filter((u) => b.assignees?.includes(u.login));
        for (const u of next) if (!issue.assignees.some((x) => x.login === u.login)) tl.push(makeEvent('assigned', VIEWER, 0, { assignee: u, assigner: VIEWER }));
        for (const u of issue.assignees) if (!next.some((x) => x.login === u.login)) tl.push(makeEvent('unassigned', VIEWER, 0, { assignee: u, assigner: VIEWER }));
        issue.assignees = next;
        issue.assignee = next[0] ?? null;
      }
      if (b.milestone !== undefined) {
        const next = MILESTONES.find((x) => x.number === b.milestone) ?? null;
        if (issue.milestone && issue.milestone.number !== next?.number) tl.push(makeEvent('demilestoned', VIEWER, 0, { milestone: { title: issue.milestone.title } }));
        if (next && issue.milestone?.number !== next.number) tl.push(makeEvent('milestoned', VIEWER, 0, { milestone: { title: next.title } }));
        issue.milestone = next;
      }
      issue.updated_at = now();
      return json(issue);
    },
  },
  {
    method: 'GET',
    path: re(String.raw`/issues/(\d+)/timeline`),
    handler: (m, url) => (find(m[3] ?? '') ? paginate(timelines[Number(m[3])] ?? [], url) : notFound()),
  },
  {
    method: 'POST',
    path: re(String.raw`/issues/(\d+)/comments`),
    handler: (m, _u, init) => {
      const issue = find(m[3] ?? '');
      if (!issue) return notFound();
      const text = body<{ body?: string }>(init).body ?? '';
      if (!text.trim()) return json({ message: 'Validation Failed', errors: [{ resource: 'IssueComment', field: 'body', code: 'missing_field' }] }, 422);
      const c = makeComment(issue.number, nextComment++, VIEWER, 0, text, 'OWNER');
      (timelines[issue.number] ??= []).push({ ...c, event: 'commented', actor: VIEWER });
      issue.comments += 1;
      return json(c, 201);
    },
  },
  {
    method: 'PATCH',
    path: re(String.raw`/issues/comments/(\d+)`),
    handler: (m, _u, init) => {
      const id = Number(m[3]);
      for (const tl of Object.values(timelines)) {
        const c = tl.find((t) => t.event === 'commented' && t.id === id);
        if (c && c.event === 'commented') {
          c.body = body<{ body?: string }>(init).body ?? c.body;
          c.updated_at = now();
          const { event: _e, actor: _a, ...comment } = c;
          return json(comment);
        }
      }
      return notFound();
    },
  },
  { method: 'GET', path: re('/labels'), handler: (_m, url) => paginate(LABELS, url) },
  { method: 'GET', path: re('/milestones'), handler: (_m, url) => paginate(MILESTONES, url) },
  { method: 'GET', path: re('/assignees'), handler: (_m, url) => paginate(Object.values(USERS).filter((u) => u.type === 'User'), url) },
];

export { OWNER, REPO };
