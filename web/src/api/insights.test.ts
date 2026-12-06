import { describe, expect, test } from 'vitest';
import { Client } from './client';
import type { Commit, Release } from './types';
import {
  committers,
  computeMetricsFromWeeks,
  computeOverview,
  dependenciesFromSbom,
  fetchStats,
  getWeekRangeIndices,
  mergeWeeksFromContributors,
  paddedMax,
  periodStart,
  rangeLabel,
  toTrafficPoints,
  transformWeeks,
  type PulseItem,
} from './insights';

const WEEK_S = 7 * 86400;

function fakeClient(responses: Array<{ status: number; body?: unknown }>) {
  const calls: string[] = [];
  const api = new Client({
    fetch: async (url) => {
      calls.push(url);
      const r = responses.shift() ?? { status: 500 };
      return new Response(r.body === undefined ? null : JSON.stringify(r.body), { status: r.status });
    },
  });
  return { api, calls };
}

describe('fetchStats', () => {
  test('polls 202 responses and returns the data', async () => {
    const waits: number[] = [];
    const { api, calls } = fakeClient([{ status: 202 }, { status: 202 }, { status: 200, body: [[1, 2, -3]] }]);
    const r = await fetchStats(api, 'o', 'r', 'code_frequency', { sleep: async (ms) => void waits.push(ms) });
    expect(r).toEqual({ status: 'ok', data: [[1, 2, -3]] });
    expect(calls).toEqual(['/api/repos/o/r/stats/code_frequency', '/api/repos/o/r/stats/code_frequency', '/api/repos/o/r/stats/code_frequency']);
    expect(waits).toEqual([1000, 1500]);
  });
  test('gives up with computing', async () => {
    const { api } = fakeClient([{ status: 202 }, { status: 202 }]);
    expect(await fetchStats(api, 'o', 'r', 'contributors', { tries: 2, sleep: async () => {} })).toEqual({ status: 'computing' });
  });
  test('204 is empty', async () => {
    const { api } = fakeClient([{ status: 204 }]);
    expect(await fetchStats(api, 'o', 'r', 'contributors')).toEqual({ status: 'empty' });
  });
  test('404 throws for the not-available state', async () => {
    const { api } = fakeClient([{ status: 404, body: { message: 'Not Found' } }]);
    await expect(fetchStats(api, 'o', 'r', 'contributors')).rejects.toMatchObject({ status: 404 });
  });
});

describe('contributors helpers', () => {
  const a = [
    { w: 1000 * WEEK_S, a: 10, d: 1, c: 2 },
    { w: 1001 * WEEK_S, a: 0, d: 0, c: 0 },
    { w: 1002 * WEEK_S, a: 5, d: 5, c: 1 },
  ];
  const b = [
    { w: 1000 * WEEK_S, a: 1, d: 0, c: 1 },
    { w: 1001 * WEEK_S, a: 3, d: 2, c: 4 },
    { w: 1002 * WEEK_S, a: 0, d: 0, c: 0 },
  ];
  test('a single week gets an empty week before it', () => {
    const w = transformWeeks([{ w: 1000 * WEEK_S, a: 1, d: 2, c: 3 }]);
    expect(w).toHaveLength(2);
    expect(w[0]?.commits).toBe(0);
    expect(w[1]?.week).toBe(1000 * WEEK_S * 1000);
  });
  test('weeks are summed across contributors', () => {
    const merged = mergeWeeksFromContributors([{ weeks: a }, { weeks: b }]);
    expect(merged.map((w) => w.commits)).toEqual([3, 4, 1]);
    const { totals, metrics } = computeMetricsFromWeeks(merged);
    expect(totals).toEqual({ commits: 8, additions: 19, deletions: 8 });
    expect(metrics.commits[1]).toEqual([1001 * WEEK_S * 1000, 4]);
  });
  test('range indices', () => {
    const weeks = transformWeeks(a);
    expect(getWeekRangeIndices(weeks)).toEqual({ from: 0, to: 2 });
    expect(getWeekRangeIndices(weeks, { from: 1001 * WEEK_S * 1000 })).toEqual({ from: 1, to: 2 });
  });
  test('padded shared max', () => {
    expect(paddedMax([3, 40, 7])).toBe(44);
    expect(paddedMax([])).toBe(0);
  });
});

describe('pulse', () => {
  const now = new Date('2026-12-06T12:00:00Z');
  test('periods and range label', () => {
    expect(periodStart('weekly', now).toISOString()).toBe('2026-11-29T12:00:00.000Z');
    expect(periodStart('daily', now).toISOString()).toBe('2026-12-05T12:00:00.000Z');
    expect(periodStart('monthly', now).toISOString()).toBe('2026-11-06T12:00:00.000Z');
    expect(rangeLabel(periodStart('weekly', now), now)).toBe('November 29, 2026 – December 6, 2026');
  });
  test('overview buckets pull requests, issues, releases and conversations', () => {
    const u = (login: string) => ({ login });
    const pulls: PulseItem[] = [
      { number: 1, title: 'merged', state: 'closed', created_at: '2026-11-20T00:00:00Z', merged_at: '2026-12-01T00:00:00Z', user: u('a') },
      { number: 2, title: 'opened', state: 'open', created_at: '2026-12-02T00:00:00Z', user: u('b') },
      { number: 3, title: 'old', state: 'open', created_at: '2026-10-01T00:00:00Z', updated_at: '2026-12-03T00:00:00Z', comments: 4, user: u('a') },
    ];
    const issues: PulseItem[] = [
      { number: 10, title: 'closed', state: 'closed', created_at: '2026-11-01T00:00:00Z', closed_at: '2026-12-04T00:00:00Z', user: u('c') },
      { number: 11, title: 'new', state: 'open', created_at: '2026-12-05T00:00:00Z', user: u('c') },
      { number: 2, title: 'pr as issue', state: 'open', created_at: '2026-12-02T00:00:00Z', pull_request: {} },
    ];
    const releases = [
      { id: 7, tag_name: 'v1', name: 'One', draft: false, published_at: '2026-12-03T00:00:00Z', created_at: '2026-12-03T00:00:00Z' },
      { id: 8, tag_name: 'v0', name: null, draft: false, published_at: '2026-01-03T00:00:00Z', created_at: '2026-01-03T00:00:00Z' },
    ] as Release[];
    const o = computeOverview({
      pulls,
      issues,
      releases,
      since: periodStart('weekly', now),
      until: now,
      period: 'weekly',
      paths: { issue: (n) => `/i/${n}`, pull: (n) => `/p/${n}`, release: (t) => `/r/${t}` },
    });
    expect(o.mergedPulls.map((p) => p.number)).toEqual([1]);
    expect(o.mergedPulls[0]?.mergedAt).toBe('2026-12-01T00:00:00Z');
    expect(o.newPulls.map((p) => p.path)).toEqual(['/p/2']);
    expect(o.closedIssues.map((p) => p.number)).toEqual([10]);
    expect(o.newIssues.map((p) => p.number)).toEqual([11]);
    expect(o.numAuthorsNewIssues).toBe(1);
    expect(o.discussions.map((d) => [d.number, d.commentsCount])).toEqual([[3, 4]]);
    expect(o.releases.map((r) => r.title)).toEqual(['One']);
    expect(o.totalPullRequests).toBe(2);
    expect(o.totalIssues).toBe(2);
  });
  test('top committers exclude merges and group by login', () => {
    const c = (login: string | null, parents = 1, name = 'N') =>
      ({ sha: Math.random().toString(), parents: Array.from({ length: parents }, () => ({ sha: 'x' })), author: login ? { login } : null, commit: { author: { name, email: `${name}@x`, date: '' } } }) as unknown as Commit;
    const top = committers([c('a'), c('b'), c('a'), c('a', 2), c(null, 1, 'Anon')]);
    expect(top.map((t) => [t.login ?? t.name, t.commits])).toEqual([
      ['a', 2],
      ['Anon', 1],
      ['b', 1],
    ]);
  });
});

test('traffic points are sorted by day', () => {
  const p = toTrafficPoints([
    { timestamp: '2026-12-02T00:00:00Z', count: 2, uniques: 1 },
    { timestamp: '2026-12-01T00:00:00Z', count: 5, uniques: 3 },
  ]);
  expect(p.map((x) => x.total)).toEqual([5, 2]);
});

test('SBOM packages become dependency rows without the root package', () => {
  const rows = dependenciesFromSbom({
    sbom: {
      SPDXID: 'SPDXRef-DOCUMENT',
      spdxVersion: 'SPDX-2.3',
      name: 'o/r',
      creationInfo: { created: '', creators: [] },
      packages: [
        { SPDXID: 'SPDXRef-repo', name: 'o/r' },
        { SPDXID: 'SPDXRef-npm-react', name: 'npm:react', versionInfo: '19.0.0', licenseConcluded: 'MIT', externalRefs: [{ referenceCategory: 'PACKAGE-MANAGER', referenceType: 'purl', referenceLocator: 'pkg:npm/react@19.0.0' }] },
        { SPDXID: 'SPDXRef-cargo-serde', name: 'serde', versionInfo: '1.0', licenseConcluded: 'NOASSERTION', externalRefs: [{ referenceCategory: 'PACKAGE-MANAGER', referenceType: 'purl', referenceLocator: 'pkg:cargo/serde@1.0' }] },
      ],
      relationships: [{ spdxElementId: 'SPDXRef-DOCUMENT', relatedSpdxElement: 'SPDXRef-repo', relationshipType: 'DESCRIBES' }],
    },
  });
  expect(rows.map((r) => [r.name, r.ecosystem, r.license])).toEqual([
    ['react', 'npm', 'MIT'],
    ['serde', 'cargo', ''],
  ]);
});
