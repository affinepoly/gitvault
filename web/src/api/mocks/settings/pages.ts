/**
 * Mock routes for GitVault Pages (VITE_GITVAULT_MOCK=1). Each repository starts with a site built
 * from `main` `/docs`; deleting it and creating it again works in memory.
 */
import type { MockRoute } from '../../../mock';
import type { PagesBuild, PagesSite, PagesUpdate } from '../../settings/pages';
import { bodyOf, isoAgo, json, key, notFound, re } from './repo';

const sites = new Map<string, PagesSite | null>();

function seed(k: string): PagesSite {
  const [owner = '', name = ''] = k.split('/');
  return {
    url: `http://127.0.0.1:8080/repos/${owner}/${name}/pages`,
    status: 'built',
    cname: null,
    custom_404: false,
    html_url: `https://${owner}.pages.gitvault.dev/${name}/`,
    build_type: 'legacy',
    source: { branch: 'main', path: '/docs' },
    public: true,
    https_enforced: true,
  };
}

function siteOf(m: RegExpMatchArray): PagesSite | null {
  const k = key(m);
  if (!sites.has(k)) sites.set(k, seed(k));
  return sites.get(k) ?? null;
}

const build = (): PagesBuild => ({
  status: 'built',
  error: { message: null },
  pusher: { login: 'affinepoly' },
  commit: '9e1c0d4f6a2b3c4d5e6f708192a3b4c5d6e7f809',
  duration: 41_230,
  created_at: isoAgo(42),
  updated_at: isoAgo(41),
});

export const pagesMockRoutes: MockRoute[] = [
  {
    method: 'GET',
    path: re('/pages'),
    handler: (m) => {
      const s = siteOf(m);
      return s ? json(s) : notFound();
    },
  },
  {
    method: 'POST',
    path: re('/pages'),
    handler: (m, _u, init) => {
      if (siteOf(m)) return json({ message: 'GitVault Pages is already enabled.', status: '409' }, 409);
      const b = bodyOf<{ build_type?: 'legacy' | 'workflow'; source?: { branch: string; path: '/' | '/docs' } }>(init);
      const s = { ...seed(key(m)), status: 'building' as const, build_type: b.build_type ?? 'legacy', source: b.source ?? { branch: 'main', path: '/' as const } };
      sites.set(key(m), s);
      return json(s, 201);
    },
  },
  {
    method: 'PUT',
    path: re('/pages'),
    handler: (m, _u, init) => {
      const s = siteOf(m);
      if (!s) return notFound();
      const b = bodyOf<PagesUpdate>(init);
      if (b.cname !== undefined) s.cname = b.cname || null;
      if (b.https_enforced !== undefined) s.https_enforced = b.https_enforced;
      if (b.build_type) s.build_type = b.build_type;
      if (b.source) s.source = b.source;
      if (b.public !== undefined) s.public = b.public;
      return { status: 204 };
    },
  },
  {
    method: 'DELETE',
    path: re('/pages'),
    handler: (m) => {
      if (!siteOf(m)) return notFound();
      sites.set(key(m), null);
      return { status: 204 };
    },
  },
  { method: 'GET', path: re('/pages/builds/latest'), handler: (m) => (siteOf(m) ? json(build()) : notFound()) },
  { method: 'POST', path: re('/pages/builds'), handler: (m) => (siteOf(m) ? json({ url: '', status: 'queued' }, 201) : notFound()) },
];
