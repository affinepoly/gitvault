import type { MockResponse, MockRoute } from '../../../mock';
import type { ProjectItem } from '../../projects';
import type { SimpleUser } from '../../issues';
import { fieldsFor, itemsFor, projectsFor, viewsFor } from './projects-fixtures';

/**
 * Dev mock routes for the Projects endpoints (VITE_GITVAULT_MOCK=1).
 *
 * `{base}` routes follow crates/api/gitvault-api-projects (`/users|orgs/{login}/projectsV2...`).
 * `GET /repos/{o}/{r}/projectsV2`, `DELETE /repos/{o}/{r}/projectsV2/{id}` and `GET {base}/{n}/views`
 * have no server route yet. State (unlinks, field edits) is kept in memory.
 */
const json = (body: unknown, status = 200): MockResponse => ({ status, body });
const notFound = (): MockResponse => json({ message: 'Not Found', documentation_url: 'https://docs.gitvault.com/rest', status: '404' }, 404);
const dec = (s: string | undefined) => decodeURIComponent(s ?? '');
const API = 'http://127.0.0.1:8080';

const ownerUser = (login: string, kind: string): SimpleUser => ({ login, id: 1, type: kind === 'orgs' ? 'Organization' : 'User', avatar_url: '' });

const unlinked = new Set<string>();
const items = new Map<string, ProjectItem[]>();

function projectItems(kind: string, login: string, number: number): ProjectItem[] {
  const key = `${kind}/${login}/${number}`;
  let list = items.get(key);
  if (!list) {
    // Items reference the repository the session last listed projects for (any repository works).
    list = itemsFor(login, lastRepo ?? 'hello', `${API}/${kind}/${login}/projectsV2/${number}`);
    items.set(key, list);
  }
  return list;
}
let lastRepo: string | undefined;

function findProject(kind: string, login: string, number: number) {
  return projectsFor(ownerUser(login, kind)).find((p) => p.number === number);
}

/** Keep only the requested field values (the crate returns Title alone when none are asked for). */
function pick(list: ProjectItem[], url: URL): ProjectItem[] {
  const ids = (url.searchParams.get('fields') ?? '').split(',').filter(Boolean).map(Number);
  return list.map((i) => ({ ...i, fields: i.fields.filter((f) => (ids.length ? ids.includes(f.id) : f.data_type === 'title')) }));
}

const BASE = String.raw`^/(users|orgs)/([^/]+)/projectsV2/(\d+)`;

export const projectsMockRoutes: MockRoute[] = [
  {
    method: 'GET',
    path: /^\/repos\/([^/]+)\/([^/]+)\/projectsV2$/,
    handler: (m) => {
      const owner = dec(m[1]);
      lastRepo = dec(m[2]);
      const key = `${owner}/${lastRepo}`;
      return json(projectsFor(ownerUser(owner, 'users')).filter((p) => !unlinked.has(`${key}#${p.id}`)));
    },
  },
  {
    method: 'DELETE',
    path: /^\/repos\/([^/]+)\/([^/]+)\/projectsV2\/(\d+)$/,
    handler: (m) => {
      unlinked.add(`${dec(m[1])}/${dec(m[2])}#${m[3]}`);
      return { status: 204 };
    },
  },
  {
    method: 'GET',
    path: new RegExp(`${BASE}$`),
    handler: (m) => findProject(m[1] ?? '', dec(m[2]), Number(m[3])) ? json(findProject(m[1] ?? '', dec(m[2]), Number(m[3]))) : notFound(),
  },
  {
    method: 'GET',
    path: new RegExp(`${BASE}/fields$`),
    handler: (m) => (findProject(m[1] ?? '', dec(m[2]), Number(m[3])) ? json(fieldsFor(`${API}/${m[1]}/${dec(m[2])}/projectsV2/${m[3]}`)) : notFound()),
  },
  {
    method: 'GET',
    path: new RegExp(`${BASE}/views$`),
    handler: (m) => {
      const url = `${API}/${m[1]}/${dec(m[2])}/projectsV2/${m[3]}`;
      return findProject(m[1] ?? '', dec(m[2]), Number(m[3])) ? json(viewsFor(url, url.replace('/projectsV2/', '/projects/'))) : notFound();
    },
  },
  {
    method: 'GET',
    path: new RegExp(`${BASE}/items$`),
    handler: (m, url) => (findProject(m[1] ?? '', dec(m[2]), Number(m[3])) ? json(pick(projectItems(m[1] ?? '', dec(m[2]), Number(m[3])), url)) : notFound()),
  },
  {
    method: 'GET',
    path: new RegExp(`${BASE}/views/(\\d+)/items$`),
    handler: (m, url) => {
      if (!findProject(m[1] ?? '', dec(m[2]), Number(m[3]))) return notFound();
      const view = viewsFor('', '').find((v) => v.number === Number(m[4]));
      if (!view) return notFound();
      let list = projectItems(m[1] ?? '', dec(m[2]), Number(m[3]));
      if (view.filter === 'is:issue') list = list.filter((i) => i.content_type === 'Issue');
      return json(pick(list, url));
    },
  },
  {
    method: 'PATCH',
    path: new RegExp(`${BASE}/items/(\\d+)$`),
    handler: (m, _url, init) => {
      const list = projectItems(m[1] ?? '', dec(m[2]), Number(m[3]));
      const item = list.find((i) => i.id === Number(m[4]));
      if (!item) return notFound();
      const body = JSON.parse(typeof init?.body === 'string' ? init.body : '{}') as { fields?: Array<{ id: number; value: unknown }> };
      const fields = fieldsFor('');
      for (const e of body.fields ?? []) {
        const f = fields.find((x) => x.id === Number(e.id));
        const slot = item.fields.find((x) => x.id === Number(e.id));
        if (!f || !slot) return json({ message: 'Validation Failed', status: '422' }, 422);
        slot.value = f.data_type === 'single_select' ? (f.options?.find((o) => o.id === e.value) ?? null) : e.value;
      }
      item.updated_at = new Date().toISOString().replace(/\.\d{3}Z$/, 'Z');
      return json(item);
    },
  },
];
