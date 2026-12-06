/**
 * Dev mock routes for the Insights endpoints the server does not mount yet
 * (VITE_GITVAULT_MOCK=1): `/stats/*` (legacy app/api/repository_stats.rb shapes), `/traffic/*`
 * (app/api/traffic.rb), `/forks`, `/dependency-graph/sbom` (SPDX 2.3 export) and `/pulls` (a
 * small list for the Pulse page; the issue mocks registered earlier win if they add `/pulls`).
 * Data is generated deterministically around the current date and matches any owner/repo.
 */
import type { MockRoute } from '../../../mock';
import { json, paginate } from '../issues';

const R = String.raw`^/repos/([^/]+)/([^/]+)`;
const re = (s: string) => new RegExp(`${R}${s}$`);

const DAY = 86_400;
const WEEK = 7 * DAY;
const PEOPLE = ['affinepoly', 'alice-chen', 'bkowalski', 'dana-ramos', 'eli-okafor', 'fmorales', 'gitvault-actions[bot]'];

/** Mulberry32: small deterministic PRNG so the charts look the same on every load. */
function rng(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const nowS = () => Math.floor(Date.now() / 1000);
/** Start of the current week (Sunday 00:00 UTC), unix seconds. */
const weekStart = () => {
  const d = new Date();
  d.setUTCHours(0, 0, 0, 0);
  d.setUTCDate(d.getUTCDate() - d.getUTCDay());
  return Math.floor(d.getTime() / 1000);
};
const iso = (s: number) => new Date(s * 1000).toISOString().replace(/\.\d{3}Z$/, 'Z');
const user = (login: string, i: number) => ({ login, id: 1000 + i, type: login.endsWith('[bot]') ? 'Bot' : 'User', html_url: `http://127.0.0.1:8080/${login}` });

function contributors() {
  const end = weekStart();
  const weeks = 78;
  return PEOPLE.map((login, i) => {
    const r = rng(17 + i * 31);
    const activity = [1, 0.7, 0.45, 0.3, 0.2, 0.12, 0.35][i] ?? 0.1;
    const startWeek = Math.floor(r() * 20) + i * 4;
    const ws = Array.from({ length: weeks }, (_, k) => {
      const w = end - (weeks - 1 - k) * WEEK;
      const on = k >= startWeek && r() < 0.35 + activity * 0.5;
      const c = on ? Math.max(1, Math.round(r() * 14 * activity + r() * 3)) : 0;
      return { w, a: c ? Math.round(c * (20 + r() * 120)) : 0, d: c ? Math.round(c * (5 + r() * 60)) : 0, c };
    });
    return { author: user(login, i), total: ws.reduce((n, w) => n + w.c, 0), weeks: ws };
  }).sort((x, y) => x.total - y.total);
}

function codeFrequency() {
  return contributorsWeeksSum().map((w) => [w.w, w.a, -w.d]);
}

function contributorsWeeksSum() {
  const all = contributors();
  return (all[0]?.weeks ?? []).map((w, k) => ({
    w: w.w,
    a: all.reduce((n, c) => n + (c.weeks[k]?.a ?? 0), 0),
    d: all.reduce((n, c) => n + (c.weeks[k]?.d ?? 0), 0),
    c: all.reduce((n, c) => n + (c.weeks[k]?.c ?? 0), 0),
  }));
}

function commitActivity() {
  const r = rng(99);
  const end = weekStart();
  return Array.from({ length: 52 }, (_, k) => {
    const days = Array.from({ length: 7 }, (_, d) => (d === 0 || d === 6 ? Math.round(r() * 2) : Math.round(r() * 9 + (k % 9 === 0 ? 6 : 0))));
    return { days, total: days.reduce((a, b) => a + b, 0), week: end - (51 - k) * WEEK };
  });
}

function traffic(kind: 'views' | 'clones') {
  const r = rng(kind === 'views' ? 5 : 6);
  const today = Math.floor(nowS() / DAY) * DAY;
  const pts = Array.from({ length: 14 }, (_, k) => {
    const base = kind === 'views' ? 40 : 8;
    const count = Math.round(base * (0.4 + r()) * (k % 7 === 5 || k % 7 === 6 ? 0.5 : 1));
    return { timestamp: iso(today - (13 - k) * DAY), count, uniques: Math.max(1, Math.round(count * (0.25 + r() * 0.3))) };
  });
  return { count: pts.reduce((n, p) => n + p.count, 0), uniques: Math.round(pts.reduce((n, p) => n + p.uniques, 0) * 0.6), [kind]: pts };
}

function forks(owner: string, repo: string) {
  const r = rng(3);
  return PEOPLE.slice(1, 6).map((login, i) => {
    const created = nowS() - Math.round((30 + i * 47 + r() * 20) * DAY);
    return {
      id: 5000 + i,
      name: repo,
      full_name: `${login}/${repo}`,
      owner: { login, id: 1001 + i, type: 'User' },
      private: false,
      fork: true,
      description: null,
      default_branch: 'main',
      html_url: `http://127.0.0.1:8080/${login}/${repo}`,
      parent: { full_name: `${owner}/${repo}` },
      stargazers_count: [12, 4, 1, 0, 0][i] ?? 0,
      forks_count: [2, 0, 1, 0, 0][i] ?? 0,
      open_issues_count: [3, 1, 0, 0, 0][i] ?? 0,
      watchers_count: [12, 4, 1, 0, 0][i] ?? 0,
      created_at: iso(created),
      updated_at: iso(created + Math.round(r() * 20 * DAY)),
      pushed_at: i === 3 ? iso(created) : iso(created + Math.round((5 + r() * 20) * DAY)),
    };
  });
}

const PKGS: Array<[string, string, string, string]> = [
  ['cargo', 'axum', '0.8.4', 'MIT'],
  ['cargo', 'serde', '1.0.228', 'MIT OR Apache-2.0'],
  ['cargo', 'tokio', '1.48.0', 'MIT'],
  ['cargo', 'sqlx', '0.8.6', 'MIT OR Apache-2.0'],
  ['cargo', 'tracing', '0.1.41', 'MIT'],
  ['cargo', 'git2', '0.20.2', 'MIT OR Apache-2.0'],
  ['npm', 'react', '19.3.1', 'MIT'],
  ['npm', 'react-dom', '19.3.1', 'MIT'],
  ['npm', '@primer/react', '38.48.0', 'MIT'],
  ['npm', '@primer/primitives', '11.10.0', 'MIT'],
  ['npm', 'react-router-dom', '7.18.7', 'MIT'],
  ['npm', 'vite', '8.4.1', 'MIT'],
  ['npm', 'typescript', '7.0.2', 'Apache-2.0'],
  ['actions', 'actions/checkout', '4', 'NOASSERTION'],
];

function sbom(owner: string, repo: string) {
  return {
    sbom: {
      SPDXID: 'SPDXRef-DOCUMENT',
      spdxVersion: 'SPDX-2.3',
      creationInfo: { created: iso(nowS() - 3600), creators: ['Tool: GitVault.com-Dependency-Graph'] },
      name: `com.gitvault.${owner}/${repo}`,
      dataLicense: 'CC0-1.0',
      documentNamespace: `http://127.0.0.1:8080/${owner}/${repo}/dependency_graph/sbom`,
      packages: [
        { SPDXID: 'SPDXRef-gitvault', name: `com.gitvault.${owner}/${repo}`, versionInfo: 'main', downloadLocation: 'git+http://127.0.0.1:8080' },
        ...PKGS.map(([eco, name, version, license]) => ({
          SPDXID: `SPDXRef-${eco}-${name.replace(/[^\w]/g, '-')}-${version}`,
          name: `${eco}:${name}`,
          versionInfo: version,
          downloadLocation: 'NOASSERTION',
          licenseConcluded: license,
          externalRefs: [{ referenceCategory: 'PACKAGE-MANAGER', referenceLocator: `pkg:${eco === 'actions' ? 'githubactions' : eco}/${name}@${version}`, referenceType: 'purl' }],
        })),
      ],
      relationships: [{ spdxElementId: 'SPDXRef-DOCUMENT', relatedSpdxElement: 'SPDXRef-gitvault', relationshipType: 'DESCRIBES' }],
    },
  };
}

function pulls() {
  const n = nowS();
  const mk = (number: number, title: string, login: string, createdDaysAgo: number, mergedDaysAgo?: number, extra: Record<string, unknown> = {}) => ({
    number,
    title,
    state: mergedDaysAgo !== undefined ? 'closed' : 'open',
    user: { login, id: 1000 + PEOPLE.indexOf(login) },
    created_at: iso(n - createdDaysAgo * DAY),
    updated_at: iso(n - Math.min(createdDaysAgo, mergedDaysAgo ?? createdDaysAgo) * DAY),
    closed_at: mergedDaysAgo !== undefined ? iso(n - mergedDaysAgo * DAY) : null,
    merged_at: mergedDaysAgo !== undefined ? iso(n - mergedDaysAgo * DAY) : null,
    comments: 0,
    draft: false,
    ...extra,
  });
  return [
    mk(58, 'Mount the actions router in gitvault-server', 'affinepoly', 4, 1),
    mk(57, 'Insights: SVG charts for the ported ChartCard', 'alice-chen', 6, 2),
    mk(56, 'Rate limit headers on 304 responses', 'bkowalski', 5, 3),
    mk(55, 'Paginate the forks list by Link header', 'dana-ramos', 2),
    mk(54, 'Wiki: render sidebar and footer pages', 'eli-okafor', 1),
    mk(49, 'Webhook delivery retries with backoff', 'bkowalski', 40, undefined, { updated_at: iso(n - 2 * DAY), comments: 6 }),
  ];
}

export const insightsMockRoutes: MockRoute[] = [
  { method: 'GET', path: re('/stats/contributors'), handler: () => json(contributors()) },
  { method: 'GET', path: re('/stats/code_frequency'), handler: () => json(codeFrequency()) },
  { method: 'GET', path: re('/stats/commit_activity'), handler: () => json(commitActivity()) },
  {
    method: 'GET',
    path: re('/stats/participation'),
    handler: () => {
      const w = commitActivity().map((x) => x.total);
      return json({ all: w, owner: w.map((x) => Math.round(x / 3)) });
    },
  },
  {
    method: 'GET',
    path: re('/stats/punch_card'),
    handler: () => {
      const r = rng(11);
      return json(Array.from({ length: 7 * 24 }, (_, i) => [Math.floor(i / 24), i % 24, Math.round(r() * (i % 24 > 8 && i % 24 < 19 ? 12 : 2))]));
    },
  },
  { method: 'GET', path: re('/traffic/views'), handler: () => json(traffic('views')) },
  { method: 'GET', path: re('/traffic/clones'), handler: () => json(traffic('clones')) },
  {
    method: 'GET',
    path: re('/traffic/popular/referrers'),
    handler: () =>
      json([
        { referrer: 'github.com', count: 112, uniques: 31 },
        { referrer: 'Google', count: 64, uniques: 40 },
        { referrer: 'news.ycombinator.com', count: 27, uniques: 22 },
        { referrer: 'docs.gitvault.com', count: 9, uniques: 6 },
      ]),
  },
  {
    method: 'GET',
    path: re('/traffic/popular/paths'),
    handler: (m) => {
      const base = `/${m[1]}/${m[2]}`;
      return json([
        { path: base, title: `${m[2]}: Self-hosted Git forge`, count: 210, uniques: 61 },
        { path: `${base}/issues`, title: `Issues · ${m[1]}/${m[2]}`, count: 75, uniques: 19 },
        { path: `${base}/blob/main/README.md`, title: `README.md at main · ${m[1]}/${m[2]}`, count: 40, uniques: 22 },
        { path: `${base}/issues/42`, title: 'Squash merge timeline event points at the head commit', count: 18, uniques: 9 },
      ]);
    },
  },
  { method: 'GET', path: re('/forks'), handler: (m, url) => paginate(forks(decodeURIComponent(m[1] ?? ''), decodeURIComponent(m[2] ?? '')), url) },
  { method: 'GET', path: re('/dependency-graph/sbom'), handler: (m) => json(sbom(decodeURIComponent(m[1] ?? ''), decodeURIComponent(m[2] ?? ''))) },
  { method: 'GET', path: re('/pulls'), handler: (_m, url) => paginate(pulls(), url, 30) },
];
