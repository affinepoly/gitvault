/**
 * Dev mock routes for the proposed wiki endpoints (src/api/wiki.ts), VITE_GITVAULT_MOCK=1.
 * One in-memory wiki per `owner/repo`, seeded from wiki-fixtures.ts; create, edit and delete
 * work until the page is reloaded. Setting `sessionStorage['gitvault-mock-wiki-empty'] = '1'`
 * starts with an empty wiki (to see the blankslate).
 */
import type { MockResponse, MockRoute } from '../../../mock';
import { cname, isFooter, isSidebar, titleFromSlug, type WikiAuthor, type WikiFormat, type WikiPage, type WikiPageInput, type WikiPageSummary, type WikiRevision } from '../../wiki';
import { WIKI_AUTHORS, WIKI_SEED } from './wiki-fixtures';

interface Rev {
  sha: string;
  message: string;
  author: WikiAuthor;
  committed_at: string;
  content: string;
  title: string;
  format: WikiFormat;
}
interface MockPage {
  path: string;
  revs: Rev[]; // newest first
}

const EXT: Record<string, string> = { markdown: 'md', textile: 'textile', rdoc: 'rdoc', org: 'org', creole: 'creole', rest: 'rest', asciidoc: 'asciidoc', mediawiki: 'mediawiki', pod: 'pod' };
const wikis = new Map<string, MockPage[]>();
let shaSeed = 0x5eed;

function fakeSha(): string {
  let out = '';
  for (let i = 0; i < 40; i++) {
    shaSeed = (shaSeed * 1103515245 + 12345) & 0x7fffffff;
    out += (shaSeed >> 16 & 15).toString(16);
  }
  return out;
}

const json = (body: unknown, status = 200, headers: Record<string, string> = {}): MockResponse => ({ status, body, headers });
const notFound = (): MockResponse => json({ message: 'Not Found', documentation_url: 'https://docs.gitvault.com/rest', status: '404' }, 404);
const invalid = (message: string, status = 422): MockResponse => json({ message, documentation_url: 'https://docs.gitvault.com/rest', status: String(status) }, status);
const now = () => new Date().toISOString().replace(/\.\d{3}Z$/, 'Z');

function wiki(owner: string, repo: string): MockPage[] {
  const key = `${owner}/${repo}`.toLowerCase();
  let w = wikis.get(key);
  if (!w) {
    const empty = typeof sessionStorage !== 'undefined' && sessionStorage.getItem('gitvault-mock-wiki-empty') === '1';
    w = empty
      ? []
      : WIKI_SEED.map((s) => ({
          path: s.path,
          revs: s.revisions.map((r, i) => ({
            sha: fakeSha(),
            message: r.message,
            author: WIKI_AUTHORS[r.author] ?? { name: r.author },
            committed_at: new Date(Date.now() - r.daysAgo * 86_400_000).toISOString().replace(/\.\d{3}Z$/, 'Z'),
            content: i === 0 ? s.content : s.content.split('\n').slice(0, Math.max(1, s.content.split('\n').length - 3 * i)).join('\n'),
            title: titleFromSlug(s.path),
            format: 'markdown' as WikiFormat,
          })),
        }));
    wikis.set(key, w);
  }
  return w;
}

const slugOf = (p: MockPage) => cname(p.path.replace(/\.[^.]+$/, ''));
const find = (w: MockPage[], slug: string) => w.find((p) => slugOf(p).toLowerCase() === slug.toLowerCase());

function summary(p: MockPage): WikiPageSummary {
  const r = p.revs[0] as Rev;
  return { title: r.title, slug: slugOf(p), path: p.path, format: r.format, sha: r.sha, updated_at: r.committed_at };
}

function special(w: MockPage[], test: (n: string) => boolean) {
  const p = w.find((x) => test(x.path));
  if (!p) return null;
  const r = p.revs[0] as Rev;
  return { slug: slugOf(p), path: p.path, format: r.format, content: r.content };
}

function full(w: MockPage[], p: MockPage, ref?: string | null): WikiPage | null {
  const r = ref ? p.revs.find((x) => x.sha.startsWith(ref)) : p.revs[0];
  if (!r) return null;
  return {
    ...summary(p),
    title: r.title,
    format: r.format,
    sha: r.sha,
    updated_at: r.committed_at,
    content: r.content,
    author: r.author,
    revision_count: p.revs.length,
    revision: ref ? r.sha : null,
    sidebar: special(w, isSidebar),
    footer: special(w, isFooter),
  };
}

const R = String.raw`^/repos/([^/]+)/([^/]+)/wiki`;
const dec = (s: string | undefined) => decodeURIComponent(s ?? '');
const input = (init?: RequestInit) => JSON.parse(typeof init?.body === 'string' ? init.body : '{}') as Partial<WikiPageInput>;
const VIEWER: WikiAuthor = WIKI_AUTHORS.affinepoly ?? { name: 'affinepoly' };

function paginate<T>(items: T[], url: URL): MockResponse {
  const per = Math.max(1, Number(url.searchParams.get('per_page') ?? 30) || 30);
  const page = Math.max(1, Number(url.searchParams.get('page') ?? 1) || 1);
  const last = Math.max(1, Math.ceil(items.length / per));
  const link = (n: number, rel: string) => {
    const u = new URL(url.href);
    u.searchParams.set('page', String(n));
    return `<${u.pathname}${u.search}>; rel="${rel}"`;
  };
  const rels = [...(page > 1 ? [link(page - 1, 'prev'), link(1, 'first')] : []), ...(page < last ? [link(page + 1, 'next'), link(last, 'last')] : [])];
  return json(items.slice((page - 1) * per, page * per), 200, rels.length ? { Link: rels.join(', ') } : {});
}

export const wikiMockRoutes: MockRoute[] = [
  {
    method: 'GET',
    path: new RegExp(`${R}$`),
    handler: (m) => {
      const w = wiki(dec(m[1]), dec(m[2]));
      return json({ writable: true, clone_url: `http://127.0.0.1:8080/${dec(m[1])}/${dec(m[2])}.wiki.git`, page_count: w.filter((p) => !p.path.startsWith('_')).length });
    },
  },
  { method: 'GET', path: new RegExp(`${R}/pages$`), handler: (m) => json(wiki(dec(m[1]), dec(m[2])).map(summary)) },
  {
    method: 'POST',
    path: new RegExp(`${R}/pages$`),
    handler: (m, _url, init) => {
      const w = wiki(dec(m[1]), dec(m[2]));
      const b = input(init);
      const title = (b.title ?? '').trim();
      if (!title) return invalid('Title can not be blank');
      if (!b.content?.trim()) return invalid('Page content can not be blank');
      const format = (b.format ?? 'markdown') as WikiFormat;
      const name = cname(title.replace(/-/g, '‐'));
      if (find(w, name)) return invalid('A page with that name already exists');
      const p: MockPage = { path: `${name}.${EXT[format] ?? 'md'}`, revs: [{ sha: fakeSha(), message: b.message?.trim() || `Created ${title} (${format})`, author: VIEWER, committed_at: now(), content: b.content, title, format }] };
      w.push(p);
      return json(full(w, p), 201);
    },
  },
  {
    method: 'GET',
    path: new RegExp(`${R}/pages/([^/]+)$`),
    handler: (m, url) => {
      const w = wiki(dec(m[1]), dec(m[2]));
      const p = find(w, dec(m[3]));
      const page = p && full(w, p, url.searchParams.get('ref'));
      return page ? json(page) : notFound();
    },
  },
  {
    method: 'PATCH',
    path: new RegExp(`${R}/pages/([^/]+)$`),
    handler: (m, _url, init) => {
      const w = wiki(dec(m[1]), dec(m[2]));
      const p = find(w, dec(m[3]));
      if (!p) return notFound();
      const b = input(init);
      const head = p.revs[0] as Rev;
      if (b.sha && b.sha !== head.sha) return invalid('Someone has edited the wiki since you started. Please reload this page and re-apply your changes.', 409);
      if (!b.content?.trim()) return invalid('Page content can not be blank');
      const title = (b.title ?? head.title).trim() || head.title;
      const format = (b.format ?? head.format) as WikiFormat;
      if (title !== head.title || format !== head.format) p.path = `${cname(title.replace(/-/g, '‐'))}.${EXT[format] ?? 'md'}`;
      p.revs.unshift({ sha: fakeSha(), message: b.message?.trim() || `Updated ${title} (${format})`, author: VIEWER, committed_at: now(), content: b.content, title, format });
      return json(full(w, p));
    },
  },
  {
    method: 'DELETE',
    path: new RegExp(`${R}/pages/([^/]+)$`),
    handler: (m) => {
      const w = wiki(dec(m[1]), dec(m[2]));
      const p = find(w, dec(m[3]));
      if (!p) return notFound();
      w.splice(w.indexOf(p), 1);
      return { status: 204 };
    },
  },
  {
    method: 'GET',
    path: new RegExp(`${R}/pages/([^/]+)/history$`),
    handler: (m, url) => {
      const p = find(wiki(dec(m[1]), dec(m[2])), dec(m[3]));
      if (!p) return notFound();
      return paginate<WikiRevision>(p.revs.map(({ sha, message, author, committed_at }) => ({ sha, message, author, committed_at })), url);
    },
  },
];
