import { describe, expect, it } from 'vitest';
import {
  codeScanningParams,
  cweNumbers,
  dependabotParams,
  facetCounts,
  formatAlertQuery,
  parseAlertQuery,
  replaceQualifier,
  secretScanningParams,
  severityRank,
  sortBySeverity,
} from './security';
import { filterCodeScanning, filterDependabot, filterSecrets } from './mocks/repo-tabs/security';
import { CODE_SCANNING_ALERTS, DEPENDABOT_ALERTS, SECRET_ALERTS } from './mocks/repo-tabs/security-fixtures';

describe('parseAlertQuery', () => {
  it('splits state, qualifiers, sort and text', () => {
    const q = parseAlertQuery('is:closed severity:high,critical package:"left pad" sort:newest some text');
    expect(q.state).toBe('closed');
    expect(q.filters).toEqual({ severity: ['high', 'critical'], package: ['left pad'] });
    expect(q.sort).toBe('newest');
    expect(q.text).toBe('some text');
  });
  it('defaults to open', () => {
    expect(parseAlertQuery('').state).toBe('open');
    expect(parseAlertQuery('ecosystem:npm').filters.ecosystem).toEqual(['npm']);
  });
  it('round-trips through formatAlertQuery', () => {
    const s = 'is:open severity:high package:"left pad" sort:oldest';
    expect(formatAlertQuery(parseAlertQuery(s))).toBe(s);
  });
});

describe('replaceQualifier', () => {
  it('sets, replaces and removes qualifiers', () => {
    expect(replaceQualifier('is:open severity:low', 'severity', 'high')).toBe('is:open severity:high');
    expect(replaceQualifier('is:open severity:low', 'severity', undefined)).toBe('is:open');
    expect(replaceQualifier('is:open', 'is', 'closed')).toBe('is:closed');
    expect(replaceQualifier('is:open', 'sort', 'newest')).toBe('is:open sort:newest');
  });
});

describe('REST parameter mapping', () => {
  it('maps Dependabot open/closed and Closed as', () => {
    expect(dependabotParams('is:open severity:high').state).toBe('open');
    expect(dependabotParams('is:open severity:high').severity).toBe('high');
    expect(dependabotParams('is:closed').state).toBe('dismissed,fixed,auto_dismissed');
    expect(dependabotParams('is:closed resolution:fixed').state).toBe('fixed');
    expect(dependabotParams('is:closed resolution:tolerable-risk,auto-dismissed').state).toBe('dismissed,auto_dismissed');
    expect(dependabotParams('sort:oldest')).toMatchObject({ sort: 'created', direction: 'asc' });
  });
  it('maps code scanning branch and tool', () => {
    expect(codeScanningParams('is:open branch:main tool:CodeQL')).toMatchObject({ state: 'open', ref: 'refs/heads/main', tool_name: 'CodeQL' });
    expect(codeScanningParams('is:closed resolution:fixed').state).toBe('fixed');
  });
  it('always hides secrets', () => {
    expect(secretScanningParams('is:closed resolution:used-in-tests')).toMatchObject({ state: 'resolved', resolution: 'used_in_tests', hide_secret: true });
  });
});

describe('severity', () => {
  it('ranks and sorts worst first, then newest', () => {
    expect(severityRank('critical')).toBeGreaterThan(severityRank('high'));
    expect(severityRank('moderate')).toBe(severityRank('medium'));
    expect(severityRank(null)).toBe(0);
    const rows = [
      { s: 'low', c: '2026-01-03' },
      { s: 'critical', c: '2026-01-01' },
      { s: 'low', c: '2026-01-04' },
    ];
    expect(sortBySeverity(rows, (r) => r.s, (r) => r.c).map((r) => r.c)).toEqual(['2026-01-01', '2026-01-04', '2026-01-03']);
  });
  it('reads CWE numbers from rule tags', () => {
    expect(cweNumbers(['security', 'external/cwe/cwe-079', 'external/cwe/cwe-116'])).toEqual([79, 116]);
  });
  it('counts facets', () => {
    expect(facetCounts(['a', 'b', 'a', null], (x) => x)).toEqual([
      { value: 'a', count: 2 },
      { value: 'b', count: 1 },
    ]);
  });
});

describe('mock filters', () => {
  it('filter fixtures like the REST handlers', () => {
    const open = filterDependabot(DEPENDABOT_ALERTS, new URLSearchParams('state=open'));
    expect(open.every((a) => a.state === 'open')).toBe(true);
    expect(filterDependabot(DEPENDABOT_ALERTS, new URLSearchParams('state=open&severity=critical')).map((a) => a.number)).toEqual([12]);
    expect(filterCodeScanning(CODE_SCANNING_ALERTS, new URLSearchParams('state=closed')).every((a) => a.state !== 'open')).toBe(true);
    expect(filterSecrets(SECRET_ALERTS, new URLSearchParams('state=resolved')).length).toBe(2);
  });
  it('fixtures never carry secret values', () => {
    expect(SECRET_ALERTS.every((a) => a.secret === undefined)).toBe(true);
  });
});
