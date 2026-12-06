/**
 * Mock routes for users, orgs, events, notifications and search (dev only,
 * VITE_GITVAULT_MOCK=1). Paths are the public API paths after `/api`.
 * Notification writes change an in-memory copy so the inbox reacts.
 */
import type { Thread } from '../api/notifications';
import type { Repository } from '../api/users';
import { registerMockRoutes, type MockResponse } from './index';
import * as fx from './accounts-fixtures';

const ok = (body: unknown, headers?: Record<string, string>): MockResponse => ({ status: 200, body, headers });
const notFound: MockResponse = { status: 404, body: { message: 'Not Found', documentation_url: 'https://docs.gitvault.com/rest', status: '404' } };

function page<T>(items: T[], url: URL, defaultPer = 30): MockResponse {
  const per = Math.min(Number(url.searchParams.get('per_page')) || defaultPer, 100);
  const p = Math.max(Number(url.searchParams.get('page')) || 1, 1);
  const last = Math.max(Math.ceil(items.length / per), 1);
  const links: string[] = [];
  const at = (n: number) => {
    const u = new URL(url.href);
    u.searchParams.set('page', String(n));
    return u.pathname.replace(/^\/api/, '') + u.search;
  };
  if (p < last) links.push(`<${at(p + 1)}>; rel="next"`, `<${at(last)}>; rel="last"`);
  if (p > 1) links.push(`<${at(1)}>; rel="first"`, `<${at(p - 1)}>; rel="prev"`);
  return ok(items.slice((p - 1) * per, p * per), links.length ? { Link: links.join(', ') } : undefined);
}

const ownerOf = (r: Repository) => r.owner.login;
const visibleRepos = (owner: string) => fx.repos.filter((r) => ownerOf(r) === owner && (!r.private || owner === fx.viewerLogin || fx.orgMembers[owner]?.includes(fx.viewerLogin)));

function sortRepos(list: Repository[], sort: string | null, direction: string | null): Repository[] {
  const key = sort ?? 'full_name';
  const dir = direction ?? (key === 'full_name' ? 'asc' : 'desc');
  const v = (r: Repository): string | number =>
    key === 'full_name' ? r.full_name.toLowerCase() : key === 'created' ? r.created_at : key === 'stars' ? r.stargazers_count : (key === 'pushed' ? r.pushed_at : r.updated_at) ?? '';
  const out = [...list].sort((a, b) => (v(a) < v(b) ? -1 : v(a) > v(b) ? 1 : 0));
  return dir === 'desc' ? out.reverse() : out;
}

let threads: Thread[] = fx.initialThreads();
const doneIds = new Set<string>();
const repoSubs = new Map<string, { subscribed: boolean; ignored: boolean }>([['acme/platform', { subscribed: true, ignored: false }]]);
const threadSubs = new Map<string, { subscribed: boolean; ignored: boolean }>();

function subscriptionBody(full: string) {
  const s = repoSubs.get(full);
  if (!s) return null;
  return { subscribed: s.subscribed, ignored: s.ignored, reason: null, created_at: fx.ago(60 * 24 * 30), url: `https://api.gitvault.test/repos/${full}/subscription`, repository_url: `https://api.gitvault.test/repos/${full}` };
}

/** Split a search query into qualifiers and free text. */
function parseQuery(q: string) {
  const quals: [string, string][] = [];
  const words: string[] = [];
  for (const m of q.matchAll(/(-?[\w-]+):("[^"]*"|\S+)|"([^"]*)"|(\S+)/g)) {
    if (m[1]) quals.push([m[1].toLowerCase(), (m[2] ?? '').replace(/^"|"$/g, '').toLowerCase()]);
    else words.push((m[3] ?? m[4] ?? '').toLowerCase());
  }
  return { quals, words };
}
const has = (hay: (string | null | undefined)[], words: string[]) => words.every((w) => hay.some((h) => h?.toLowerCase().includes(w)));

function searchRepos(q: string): Repository[] {
  const { quals, words } = parseQuery(q);
  return fx.repos.filter((r) => {
    if (r.private && ownerOf(r) !== fx.viewerLogin && !fx.orgMembers[ownerOf(r)]?.includes(fx.viewerLogin)) return false;
    for (const [k, v] of quals) {
      if ((k === 'user' || k === 'org' || k === 'owner') && ownerOf(r).toLowerCase() !== v) return false;
      if (k === 'language' && (r.language ?? '').toLowerCase() !== v) return false;
      if (k === 'topic' && !(r.topics ?? []).includes(v)) return false;
      if (k === 'is' && v === 'public' && r.private) return false;
      if (k === 'is' && v === 'private' && !r.private) return false;
      if (k === 'archived' && String(r.archived) !== v) return false;
      if (k === 'fork' && v === 'false' && r.fork) return false;
      if (k === 'repo' && r.full_name.toLowerCase() !== v) return false;
      if (k === 'stars') {
        const m = v.match(/^(>=?|<=?)?(\d+)$/);
        const n = Number(m?.[2] ?? 0);
        const op = m?.[1] ?? '>=';
        const c = r.stargazers_count;
        if (!(op === '>' ? c > n : op === '>=' ? c >= n : op === '<' ? c < n : c <= n)) return false;
      }
    }
    return has([r.name, r.full_name, r.description, ...(r.topics ?? [])], words);
  });
}

function searchIssues(q: string) {
  const { quals, words } = parseQuery(q);
  return fx.issues.filter((i) => {
    const full = i.repository_url.split('/repos/')[1] ?? '';
    const isPr = Boolean(i.pull_request);
    for (const [k, v] of quals) {
      if (k === 'is' || k === 'type' || k === 'state') {
        if ((v === 'pr' || v === 'pull-request') && !isPr) return false;
        if (v === 'issue' && isPr) return false;
        if ((v === 'open' || v === 'closed') && i.state !== v) return false;
        if (v === 'merged' && !i.pull_request?.merged_at) return false;
        if (v === 'draft' && !i.draft) return false;
      }
      const me = (s: string) => (s === '@me' ? fx.viewerLogin : s);
      if (k === 'author' && i.user.login !== me(v)) return false;
      if (k === 'assignee' && !i.assignees.some((a) => a.login === me(v))) return false;
      if (k === 'involves' && i.user.login !== me(v) && !i.assignees.some((a) => a.login === me(v)) && !(isPr && full.startsWith('acme/'))) return false;
      if (k === 'review-requested' && !(isPr && i.user.login !== me(v) && i.state === 'open')) return false;
      if (k === 'repo' && full.toLowerCase() !== v) return false;
      if ((k === 'user' || k === 'org') && !full.toLowerCase().startsWith(`${v}/`)) return false;
      if (k === 'label' && !i.labels.some((l) => l.name.toLowerCase() === v)) return false;
    }
    return has([i.title, i.body, full], words);
  });
}

function searchUsers(q: string) {
  const { quals, words } = parseQuery(q);
  const all = [...Object.values(fx.users), ...Object.values(fx.orgs)];
  return all
    .filter((u) => {
      for (const [k, v] of quals) {
        if (k === 'type' && u.type.toLowerCase() !== (v === 'org' ? 'organization' : v)) return false;
        if (k === 'location' && !(u.location ?? '').toLowerCase().includes(v)) return false;
      }
      return has([u.login, u.name, 'bio' in u ? u.bio : null, 'description' in u ? u.description : null], words);
    })
    .map((u) => ({ ...fx.sUser(u.login), name: u.name, score: 1 }));
}

function searchResponse<T>(items: T[], url: URL): MockResponse {
  const per = Number(url.searchParams.get('per_page')) || 30;
  const p = Number(url.searchParams.get('page')) || 1;
  return ok({ total_count: items.length, incomplete_results: false, items: items.slice((p - 1) * per, p * per) });
}

registerMockRoutes([
  { method: 'GET', path: /^\/user$/, handler: () => ok({ ...fx.users[fx.viewerLogin], private_gists: 2, total_private_repos: 1, owned_private_repos: 1, two_factor_authentication: true }) },
  {
    method: 'GET',
    path: /^\/user\/repos$/,
    handler: (_m, url) => {
      const mine = fx.repos.filter((r) => ownerOf(r) === fx.viewerLogin || fx.orgMembers[ownerOf(r)]?.includes(fx.viewerLogin));
      return page(sortRepos(mine, url.searchParams.get('sort') ?? 'pushed', url.searchParams.get('direction')), url);
    },
  },
  { method: 'GET', path: /^\/user\/orgs$/, handler: () => ok((fx.userOrgs[fx.viewerLogin] ?? []).map((o) => fx.orgs[o])) },
  {
    method: 'GET',
    path: /^\/users\/([^/]+)$/,
    handler: (m) => {
      const login = decodeURIComponent(m[1] ?? '');
      const u = fx.users[login];
      if (u) return ok(u);
      const o = fx.orgs[login];
      // Legacy `/users/{org}` answers with the organization's user-shaped hash.
      return o ? ok({ ...fx.sUser(login), name: o.name, company: null, blog: o.blog, location: o.location, email: o.email, hireable: null, bio: o.description, twitter_username: null, public_repos: o.public_repos, public_gists: 0, followers: o.followers, following: 0, created_at: o.created_at, updated_at: o.updated_at }) : notFound;
    },
  },
  {
    method: 'GET',
    path: /^\/users\/([^/]+)\/repos$/,
    handler: (m, url) => {
      const login = decodeURIComponent(m[1] ?? '');
      if (!fx.users[login] && !fx.orgs[login]) return notFound;
      return page(sortRepos(visibleRepos(login), url.searchParams.get('sort'), url.searchParams.get('direction')), url);
    },
  },
  {
    method: 'GET',
    path: /^\/users\/([^/]+)\/starred$/,
    handler: (m, url) => {
      const login = decodeURIComponent(m[1] ?? '');
      if (!fx.users[login]) return notFound;
      return page((fx.starred[login] ?? []).map((f) => fx.repoByName(f)).filter((r): r is Repository => Boolean(r)), url);
    },
  },
  { method: 'GET', path: /^\/users\/([^/]+)\/orgs$/, handler: (m) => ok((fx.userOrgs[decodeURIComponent(m[1] ?? '')] ?? []).map((o) => fx.orgs[o])) },
  { method: 'GET', path: /^\/users\/([^/]+)\/followers$/, handler: (m, url) => page((fx.follows[decodeURIComponent(m[1] ?? '')]?.followers ?? []).map(fx.sUser), url) },
  { method: 'GET', path: /^\/users\/([^/]+)\/following$/, handler: (m, url) => page((fx.follows[decodeURIComponent(m[1] ?? '')]?.following ?? []).map(fx.sUser), url) },
  { method: 'GET', path: /^\/users\/([^/]+)\/received_events(\/public)?$/, handler: (_m, url) => page(fx.receivedEvents, url) },
  { method: 'GET', path: /^\/users\/([^/]+)\/events(\/public)?$/, handler: (m, url) => page(fx.userEvents[decodeURIComponent(m[1] ?? '')] ?? [], url) },

  { method: 'GET', path: /^\/orgs\/([^/]+)$/, handler: (m) => fx.orgs[decodeURIComponent(m[1] ?? '')] ? ok(fx.orgs[decodeURIComponent(m[1] ?? '')]) : notFound },
  {
    method: 'GET',
    path: /^\/orgs\/([^/]+)\/repos$/,
    handler: (m, url) => {
      const login = decodeURIComponent(m[1] ?? '');
      if (!fx.orgs[login]) return notFound;
      let list = visibleRepos(login);
      const type = url.searchParams.get('type');
      if (type === 'public') list = list.filter((r) => !r.private);
      if (type === 'private') list = list.filter((r) => r.private);
      if (type === 'forks') list = list.filter((r) => r.fork);
      if (type === 'sources') list = list.filter((r) => !r.fork);
      return page(sortRepos(list, url.searchParams.get('sort') ?? 'updated', url.searchParams.get('direction')), url);
    },
  },
  { method: 'GET', path: /^\/orgs\/([^/]+)\/(public_)?members$/, handler: (m, url) => (fx.orgs[decodeURIComponent(m[1] ?? '')] ? page((fx.orgMembers[decodeURIComponent(m[1] ?? '')] ?? []).map(fx.sUser), url) : notFound) },
  { method: 'GET', path: /^\/orgs\/([^/]+)\/teams$/, handler: (m, url) => (fx.orgs[decodeURIComponent(m[1] ?? '')] ? page(fx.orgTeams[decodeURIComponent(m[1] ?? '')] ?? [], url) : notFound) },
  { method: 'GET', path: /^\/orgs\/([^/]+)\/events$/, handler: (m, url) => page(fx.receivedEvents.filter((e) => e.org?.login === decodeURIComponent(m[1] ?? '')), url) },

  {
    method: 'GET',
    path: /^\/notifications$/,
    handler: (_m, url) => {
      const all = url.searchParams.get('all') === 'true';
      const participating = url.searchParams.get('participating') === 'true';
      const list = threads
        .filter((t) => !doneIds.has(t.id))
        .filter((t) => all || t.unread)
        .filter((t) => !participating || !['subscribed', 'ci_activity'].includes(t.reason))
        .sort((a, b) => b.updated_at.localeCompare(a.updated_at));
      return page(list, url, 50);
    },
  },
  {
    method: 'PUT',
    path: /^\/notifications$/,
    handler: () => {
      threads = threads.map((t) => ({ ...t, unread: false, last_read_at: fx.ago(0) }));
      return { status: 205 };
    },
  },
  { method: 'GET', path: /^\/notifications\/threads\/(\d+)$/, handler: (m) => ok(threads.find((t) => t.id === m[1])) },
  {
    method: 'PATCH',
    path: /^\/notifications\/threads\/(\d+)$/,
    handler: (m) => {
      threads = threads.map((t) => (t.id === m[1] ? { ...t, unread: false, last_read_at: fx.ago(0) } : t));
      return { status: 205 };
    },
  },
  {
    method: 'DELETE',
    path: /^\/notifications\/threads\/(\d+)$/,
    handler: (m) => {
      doneIds.add(m[1] ?? '');
      return { status: 204 };
    },
  },
  {
    method: 'GET',
    path: /^\/notifications\/threads\/(\d+)\/subscription$/,
    handler: (m) => {
      const s = threadSubs.get(m[1] ?? '') ?? { subscribed: true, ignored: false };
      return ok({ ...s, reason: 'manual', created_at: fx.ago(60), url: `https://api.gitvault.test/notifications/threads/${m[1]}/subscription`, thread_url: `https://api.gitvault.test/notifications/threads/${m[1]}` });
    },
  },
  {
    method: 'PUT',
    path: /^\/notifications\/threads\/(\d+)\/subscription$/,
    handler: (m, _url, init) => {
      const body = JSON.parse(String(init?.body ?? '{}')) as { ignored?: boolean };
      const s = { subscribed: !body.ignored, ignored: Boolean(body.ignored) };
      threadSubs.set(m[1] ?? '', s);
      return ok({ ...s, reason: 'manual', created_at: fx.ago(0), url: '', thread_url: '' });
    },
  },
  {
    method: 'DELETE',
    path: /^\/notifications\/threads\/(\d+)\/subscription$/,
    handler: (m) => {
      threadSubs.set(m[1] ?? '', { subscribed: false, ignored: false });
      return { status: 204 };
    },
  },
  {
    method: 'PUT',
    path: /^\/repos\/([^/]+)\/([^/]+)\/notifications$/,
    handler: (m) => {
      const full = `${m[1]}/${m[2]}`;
      threads = threads.map((t) => (t.repository.full_name === full ? { ...t, unread: false, last_read_at: fx.ago(0) } : t));
      return { status: 205 };
    },
  },
  { method: 'GET', path: /^\/repos\/([^/]+)\/([^/]+)\/subscription$/, handler: (m) => subscriptionBody(`${m[1]}/${m[2]}`) ? ok(subscriptionBody(`${m[1]}/${m[2]}`)) : notFound },
  {
    method: 'PUT',
    path: /^\/repos\/([^/]+)\/([^/]+)\/subscription$/,
    handler: (m, _url, init) => {
      const full = `${m[1]}/${m[2]}`;
      const body = JSON.parse(String(init?.body ?? '{}')) as { subscribed?: boolean; ignored?: boolean };
      repoSubs.set(full, { subscribed: Boolean(body.subscribed), ignored: Boolean(body.ignored) });
      return ok(subscriptionBody(full));
    },
  },
  {
    method: 'DELETE',
    path: /^\/repos\/([^/]+)\/([^/]+)\/subscription$/,
    handler: (m) => {
      repoSubs.delete(`${m[1]}/${m[2]}`);
      return { status: 204 };
    },
  },

  {
    method: 'GET',
    path: /^\/search\/repositories$/,
    handler: (_m, url) => {
      const sort = url.searchParams.get('sort');
      let list = searchRepos(url.searchParams.get('q') ?? '').map((r) => ({ ...r, score: 1 }));
      if (sort === 'stars') list = list.sort((a, b) => b.stargazers_count - a.stargazers_count);
      if (sort === 'forks') list = list.sort((a, b) => b.forks_count - a.forks_count);
      if (sort === 'updated') list = list.sort((a, b) => b.updated_at.localeCompare(a.updated_at));
      if (url.searchParams.get('order') === 'asc') list.reverse();
      return searchResponse(list, url);
    },
  },
  {
    method: 'GET',
    path: /^\/search\/issues$/,
    handler: (_m, url) => {
      const list = searchIssues(url.searchParams.get('q') ?? '');
      const sort = url.searchParams.get('sort');
      if (sort === 'updated' || sort === 'created') list.sort((a, b) => b[`${sort}_at`].localeCompare(a[`${sort}_at`]));
      if (sort === 'comments') list.sort((a, b) => b.comments - a.comments);
      return searchResponse(list, url);
    },
  },
  { method: 'GET', path: /^\/search\/users$/, handler: (_m, url) => searchResponse(searchUsers(url.searchParams.get('q') ?? ''), url) },
]);
