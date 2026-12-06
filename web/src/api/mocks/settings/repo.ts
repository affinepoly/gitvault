/**
 * Mock routes for the General, Collaborators and Email notifications settings
 * (VITE_GITVAULT_MOCK=1). State lives in memory per repository, so renames, feature toggles,
 * archive and collaborator changes show up after a reload of the page data.
 *
 * GET/PATCH/DELETE /repos/{o}/{r} are served by the real server; they are mocked here so the
 * settings pages have a repository with admin permissions and the merge settings in mock mode.
 * The repository itself comes from ../sample-repo.ts, the single source every page reads.
 */
import type { MockResponse, MockRoute } from '../../../mock';
import type { Collaborator, EmailNotificationSettings, Invitation, RepoSettings, RepoTeam } from '../../settings/repo';
import { ORGS, deleteMockRepo, mockRepo, renameMockRepo, repositoryResponse } from '../sample-repo';

const R = String.raw`^/repos/([^/]+)/([^/]+)`;
export const re = (s: string) => new RegExp(`${R}${s}$`);
export const json = (body: unknown, status = 200): MockResponse => ({ status, body });
export const notFound = (): MockResponse => json({ message: 'Not Found', documentation_url: 'https://docs.gitvault.com/rest', status: '404' }, 404);
export const unprocessable = (message: string, field?: string): MockResponse =>
  json({ message: 'Validation Failed', errors: [{ resource: 'Repository', field, code: 'custom', message }], status: '422' }, 422);
export const bodyOf = <T>(init?: RequestInit): T => JSON.parse(typeof init?.body === 'string' && init.body ? init.body : '{}') as T;
export const isoAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString().replace(/\.\d{3}Z$/, 'Z');
export const key = (m: RegExpMatchArray) => `${decodeURIComponent(m[1] ?? '')}/${decodeURIComponent(m[2] ?? '')}`;

const u = (login: string, id: number) => ({ login, id, avatar_url: '', html_url: `http://127.0.0.1:8080/${login}`, type: 'User' });

const collabs = new Map<string, Collaborator[]>();
const invites = new Map<string, Invitation[]>();
const teams = new Map<string, RepoTeam[]>();
const emails = new Map<string, EmailNotificationSettings>();
let nextInvite = 70;

const perms = (role: string) => ({
  admin: role === 'admin',
  maintain: role === 'admin' || role === 'maintain',
  push: role !== 'read' && role !== 'triage',
  triage: role !== 'read',
  pull: true,
});
const collaborator = (login: string, id: number, role: string): Collaborator => ({ ...u(login, id), role_name: role, permissions: perms(role) });

function collabsOf(m: RegExpMatchArray): Collaborator[] {
  const k = key(m);
  let list = collabs.get(k);
  if (!list) {
    const owner = k.split('/')[0] ?? '';
    list = [
      ...(ORGS.has(owner) ? [] : [collaborator(owner, 1, 'admin')]),
      collaborator('alice', 2, 'write'),
      collaborator('bob', 3, 'maintain'),
      collaborator('carol', 4, 'read'),
      collaborator('dave', 5, 'triage'),
    ];
    collabs.set(k, list);
  }
  return list;
}

function invitesOf(m: RegExpMatchArray): Invitation[] {
  const k = key(m);
  let list = invites.get(k);
  if (!list) {
    list = [{ id: 61, invitee: u('erin', 6), inviter: u(k.split('/')[0] ?? 'affinepoly', 1), permissions: 'write', created_at: isoAgo(60 * 26) }];
    invites.set(k, list);
  }
  return list;
}

function teamsOf(m: RegExpMatchArray): RepoTeam[] {
  const k = key(m);
  const owner = k.split('/')[0] ?? '';
  if (!ORGS.has(owner)) return [];
  let list = teams.get(k);
  if (!list) {
    list = [
      { id: 11, name: 'Core', slug: 'core', description: 'Maintainers of the core services', permission: 'maintain', members_count: 4, organization: { login: owner } },
      { id: 12, name: 'Docs', slug: 'docs', description: null, permission: 'push', members_count: 2, organization: { login: owner } },
    ];
    teams.set(k, list);
  }
  return list;
}

function emailsOf(m: RegExpMatchArray): EmailNotificationSettings {
  const k = key(m);
  let e = emails.get(k);
  if (!e) {
    e = { addresses: ['commits@example.com'], approved_header: null, active: true };
    emails.set(k, e);
  }
  return e;
}

const roleFromBody = (p?: string) => ({ pull: 'read', read: 'read', triage: 'triage', push: 'write', write: 'write', maintain: 'maintain', admin: 'admin' })[p ?? 'push'] ?? 'write';

export const repoSettingsMockRoutes: MockRoute[] = [
  {
    method: 'GET',
    path: re(''),
    handler: (m) => {
      const r = mockRepo(m);
      return r ? json(repositoryResponse(r)) : notFound();
    },
  },
  {
    method: 'PATCH',
    path: re(''),
    handler: (m, _u, init) => {
      const r = mockRepo(m);
      if (!r) return notFound();
      const b = bodyOf<Partial<RepoSettings>>(init);
      if (b.name !== undefined) {
        if (!/^[A-Za-z0-9._-]{1,100}$/.test(b.name)) return unprocessable('name is invalid', 'name');
        const [owner = ''] = key(m).split('/');
        if (b.name !== r.name) renameMockRepo(key(m), owner, b.name);
      }
      const { name: _n, ...rest } = b;
      Object.assign(r, rest);
      if (b.visibility) r.private = b.visibility !== 'public';
      else if (b.private !== undefined) r.visibility = b.private ? 'private' : 'public';
      r.updated_at = isoAgo(0);
      return json(repositoryResponse(r));
    },
  },
  {
    method: 'DELETE',
    path: re(''),
    handler: (m) => {
      if (!mockRepo(m)) return notFound();
      deleteMockRepo(key(m));
      return { status: 204 };
    },
  },
  {
    method: 'POST',
    path: re('/transfer'),
    handler: (m, _u, init) => {
      const r = mockRepo(m);
      if (!r) return notFound();
      const b = bodyOf<{ new_owner?: string; new_name?: string }>(init);
      if (!b.new_owner) return unprocessable('new_owner is missing', 'new_owner');
      return json({ ...r, owner: { login: b.new_owner }, name: b.new_name ?? r.name, full_name: `${b.new_owner}/${b.new_name ?? r.name}` }, 202);
    },
  },
  { method: 'GET', path: re('/branches'), handler: () => json(['main', 'develop', 'release/v1', 'feature/settings'].map((name) => ({ name, protected: name === 'main', commit: { sha: '0'.repeat(40), url: '' } }))) },
  { method: 'GET', path: re('/collaborators'), handler: (m) => json(collabsOf(m)) },
  {
    method: 'PUT',
    path: re('/collaborators/([^/]+)'),
    handler: (m, _u, init) => {
      const login = decodeURIComponent(m[3] ?? '');
      const role = roleFromBody(bodyOf<{ permission?: string }>(init).permission);
      const existing = collabsOf(m).find((c) => c.login === login);
      if (existing) {
        existing.role_name = role;
        existing.permissions = perms(role);
        return { status: 204 };
      }
      const pending = invitesOf(m).find((i) => i.invitee?.login === login);
      if (pending) {
        pending.permissions = role as Invitation['permissions'];
        return { status: 204 };
      }
      const inv: Invitation = { id: nextInvite++, invitee: u(login, 100 + nextInvite), inviter: u('affinepoly', 1), permissions: role as Invitation['permissions'], created_at: isoAgo(0) };
      invitesOf(m).push(inv);
      return json(inv, 201);
    },
  },
  {
    method: 'DELETE',
    path: re('/collaborators/([^/]+)'),
    handler: (m) => {
      const list = collabsOf(m);
      const i = list.findIndex((c) => c.login === decodeURIComponent(m[3] ?? ''));
      if (i < 0) return notFound();
      list.splice(i, 1);
      return { status: 204 };
    },
  },
  { method: 'GET', path: re('/invitations'), handler: (m) => json(invitesOf(m)) },
  {
    method: 'PATCH',
    path: re(String.raw`/invitations/(\d+)`),
    handler: (m, _u, init) => {
      const inv = invitesOf(m).find((i) => i.id === Number(m[3]));
      if (!inv) return notFound();
      inv.permissions = roleFromBody(bodyOf<{ permissions?: string }>(init).permissions) as Invitation['permissions'];
      return json(inv);
    },
  },
  {
    method: 'DELETE',
    path: re(String.raw`/invitations/(\d+)`),
    handler: (m) => {
      const list = invitesOf(m);
      const i = list.findIndex((x) => x.id === Number(m[3]));
      if (i < 0) return notFound();
      list.splice(i, 1);
      return { status: 204 };
    },
  },
  { method: 'GET', path: re('/teams'), handler: (m) => json(teamsOf(m)) },
  {
    method: 'PUT',
    path: /^\/orgs\/([^/]+)\/teams\/([^/]+)\/repos\/([^/]+)\/([^/]+)$/,
    handler: (m, _u, init) => {
      const rm = ['', m[3] ?? '', m[4] ?? ''] as unknown as RegExpMatchArray;
      const t = teamsOf(rm).find((x) => x.slug === decodeURIComponent(m[2] ?? ''));
      const permission = bodyOf<{ permission?: string }>(init).permission ?? 'push';
      if (t) t.permission = permission;
      return { status: 204 };
    },
  },
  {
    method: 'DELETE',
    path: /^\/orgs\/([^/]+)\/teams\/([^/]+)\/repos\/([^/]+)\/([^/]+)$/,
    handler: (m) => {
      const rm = ['', m[3] ?? '', m[4] ?? ''] as unknown as RegExpMatchArray;
      const list = teamsOf(rm);
      const i = list.findIndex((x) => x.slug === decodeURIComponent(m[2] ?? ''));
      if (i >= 0) list.splice(i, 1);
      return { status: 204 };
    },
  },
  { method: 'GET', path: re('/notifications/email'), handler: (m) => json(emailsOf(m)) },
  {
    method: 'PUT',
    path: re('/notifications/email'),
    handler: (m, _u, init) => {
      const e = emailsOf(m);
      Object.assign(e, bodyOf<Partial<EmailNotificationSettings>>(init));
      return json(e);
    },
  },
  {
    method: 'DELETE',
    path: re('/notifications/email'),
    handler: (m) => {
      emails.set(key(m), { addresses: [], approved_header: null, active: false });
      return { status: 204 };
    },
  },
];
