import { describe, expect, it } from 'vitest';

import { CODE_SCANNING_ALERTS, CODE_SCANNING_INSTANCES, DEPENDABOT_ALERTS, SECRET_ALERTS } from '../../api/mocks/repo-tabs/security-fixtures';
import { affectedBranches, codeScanningStateLabel, dependabotClosedReason, dependabotRow, dependabotSeverity, indicatorsForDisplay, orderDependabotRows, qualifierOptions, reverseTruncatePath, secretRow } from './mappers';

describe('security view mappers', () => {
  it('maps Dependabot closed states to legacy closed-as slugs', () => {
    const byState = (s: string) => DEPENDABOT_ALERTS.find((a) => a.state === s)!;
    expect(dependabotClosedReason(byState('fixed'))).toBe('fixed');
    expect(dependabotClosedReason(byState('auto_dismissed'))).toBe('auto-dismissed');
    expect(dependabotClosedReason(byState('dismissed'))).toBe('tolerable-risk');
    expect(dependabotClosedReason(byState('open'))).toBeNull();
  });

  it('normalises severities and builds rows', () => {
    expect(dependabotSeverity('medium')).toBe('moderate');
    expect(dependabotSeverity('bogus')).toBeNull();
    const a = DEPENDABOT_ALERTS[0]!;
    const row = dependabotRow(a, '/x');
    expect(row.number).toBe(a.number);
    expect(row.packageName).toBe(a.dependency.package.name);
    expect(row.url).toBe('/x');
  });

  it('orders rows worst first for "most important"', () => {
    const rows = DEPENDABOT_ALERTS.map((a) => dependabotRow(a, ''));
    const sorted = orderDependabotRows(rows, null);
    expect(sorted[0]!.severity).toBe('critical');
    const byPkg = orderDependabotRows(rows, 'package-name').map((r) => r.packageName);
    expect(byPkg).toEqual([...byPkg].sort((x, y) => x.localeCompare(y)));
  });

  it('never fills the secret preview from fixtures', () => {
    for (const a of SECRET_ALERTS) expect(secretRow(a).raw_secret).toBeNull();
    const resolved = SECRET_ALERTS.find((a) => a.state === 'resolved')!;
    expect(secretRow(resolved).is_closed).toBe(true);
  });

  it('labels code scanning states and truncates paths from the left', () => {
    expect(CODE_SCANNING_ALERTS.map(codeScanningStateLabel)).toContain('fixed');
    expect(reverseTruncatePath('short.ts', 12)).toBe('short.ts');
    expect(reverseTruncatePath('aaaa/bbbb/cccc/file.ts', 12).startsWith('…/')).toBe(true);
  });

  it('derives affected branches from instances', () => {
    const n = Number(Object.keys(CODE_SCANNING_INSTANCES).find((k) => (CODE_SCANNING_INSTANCES[Number(k)]?.length ?? 0) > 1));
    const branches = affectedBranches(CODE_SCANNING_INSTANCES[n]!, (b) => `/b/${b}`);
    expect(branches.length).toBeGreaterThan(1);
    expect(branches[0]!.path).toBe(`/b/${branches[0]!.name}`);
    expect(affectedBranches([{ ...CODE_SCANNING_INSTANCES[n]![0]!, ref: 'refs/pull/1/merge' }], (b) => b)).toEqual([]);
  });

  it('builds toggling qualifier options and overview indicators', () => {
    const opts = qualifierOptions('is:open validity:active', 'validity', [{ value: 'active', label: 'Active' }, { value: 'inactive', label: 'Inactive' }], 'active');
    expect(opts[0]).toMatchObject({ checked: true, query: 'is:open' });
    expect(opts[1]!.query).toContain('validity:inactive');
    expect(indicatorsForDisplay('enabled')).toEqual(['Enabled', 'success']);
    expect(indicatorsForDisplay('needs_setup')[0]).toBe('Needs setup');
  });
});
