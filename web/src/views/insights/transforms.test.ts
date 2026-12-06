import { describe, expect, it } from 'vitest';
import type { Repo } from '../../api/types';
import { toMetrics } from '../../legacy/repos-code-frequency/types';
import { transformPopularContent, transformReferringSites, transformTrafficData } from '../../legacy/repos-traffic/transform-traffic-data';
import { applyForkControls, DEFAULT_CONTROLS, parseControls, socialCount } from './forks';

describe('transformTrafficData', () => {
  it('sorts by date, formats MM/DD and splits total and unique', () => {
    const counts = [
      { date: new Date('2026-12-02T00:00:00Z'), total: 5, unique: 2 },
      { date: new Date('2026-12-01T00:00:00Z'), total: 3, unique: 1 },
    ];
    const r = transformTrafficData({ summary: { total: 8, unique: 3 }, counts }, { includeUnique: false });
    expect(r.categories).toEqual(['12/01', '12/02']);
    expect(r.chartData).toEqual([{ name: 'Total', data: [3, 5] }]);
    expect(r.maxValue).toBe(5);
    expect(transformTrafficData({ summary: { total: 0, unique: 0 }, counts: [] }).chartData).toEqual([]);
  });

  it('maps referrers and paths with fallbacks', () => {
    expect(transformReferringSites([{ referrer: '', count: 2, uniques: 1 }])[0]).toMatchObject({ id: 'unknown-0', site: 'Unknown', views: 2 });
    expect(transformPopularContent([{ path: '/a/b', title: 'B', count: 4, uniques: 2 }])[0]).toMatchObject({ site: 'B', path: '/a/b', uniqueVisitors: 2 });
  });
});

describe('code frequency', () => {
  it('converts seconds to ms and splits series', () => {
    expect(toMetrics([[100, 5, -3]])).toEqual({ additions: [[100000, 5]], deletions: [[100000, -3]] });
  });
});

const fork = (name: string, o: Partial<Repo>): Repo => ({ id: name.length, name, full_name: `${name}/hello`, owner: { login: name }, ...o }) as unknown as Repo;

describe('fork controls', () => {
  const now = new Date('2026-12-06T00:00:00Z');
  const forks = [
    fork('a', { stargazers_count: 1, created_at: '2026-01-01T00:00:00Z', pushed_at: '2026-06-01T00:00:00Z' }),
    fork('bb', { stargazers_count: 9, created_at: '2026-02-01T00:00:00Z', pushed_at: '2026-03-01T00:00:00Z' }),
    fork('ccc', { stargazers_count: 0, created_at: '2026-05-01T00:00:00Z', pushed_at: '2026-05-01T00:00:00Z' }),
    fork('dddd', { stargazers_count: 4, created_at: '2020-01-01T00:00:00Z', pushed_at: '2020-02-01T00:00:00Z' }),
  ];

  it('defaults to active forks of the last 2 years, most starred first', () => {
    expect(applyForkControls(forks, DEFAULT_CONTROLS, now).map((f) => f.name)).toEqual(['bb', 'a']);
  });

  it('filters inactive and starred, all time, sorted by update', () => {
    const r = applyForkControls(forks, { period: '', include: ['inactive', 'starred'], sort: 'last_updated' }, now);
    expect(r.map((f) => f.name)).toEqual(['a', 'ccc', 'bb', 'dddd']);
  });

  it('parses URL parameters with defaults', () => {
    expect(parseControls(new URLSearchParams(''))).toEqual(DEFAULT_CONTROLS);
    expect(parseControls(new URLSearchParams('period=&include=archived,bogus&sort_by=open_issue_counts'))).toEqual({ period: '', include: ['archived'], sort: 'open_issue_counts' });
  });

  it('formats social counts', () => {
    expect(socialCount(999)).toBe('999');
    expect(socialCount(1250)).toBe('1.2k');
  });
});
