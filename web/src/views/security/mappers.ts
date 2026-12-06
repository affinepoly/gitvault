/**
 * REST alert → props of the ported legacy components. Pure functions, unit tested.
 */
import { replaceQualifier, sortBySeverity, type CodeScanningAlert, type CodeScanningInstance, type DependabotAlert, type SecretLocationDetails, type SecretScanningAlert } from '../../api/security';
import type { AffectedBranch } from '../../legacy/code-scanning-alert-sidebar/CodeScanningAlertSidebar';
import type { DependabotAlert as DependabotRow, DependabotAlertSeverity } from '../../legacy/dependabot-alert-list/types';
import type { Alert as SecretRow, FilterOption as SecretFilterOption, ResolutionType } from '../../legacy/secret-scanning-alerts/types';
import { shortRef } from './paths';

/** REST `dismissed_reason` (`tolerable_risk`) → legacy closed-as slug (`tolerable-risk`). */
export function dependabotClosedReason(a: DependabotAlert): string | null {
  if (a.state === 'fixed') return 'fixed';
  if (a.state === 'auto_dismissed') return 'auto-dismissed';
  if (a.state === 'dismissed') return a.dismissed_reason ? a.dismissed_reason.replace(/_/g, '-') : null;
  return null;
}

export const dependabotSeverity = (s: string | null | undefined): DependabotAlertSeverity | null =>
  s === 'medium' ? 'moderate' : s === 'critical' || s === 'high' || s === 'moderate' || s === 'low' ? s : null;

export function dependabotRow(a: DependabotAlert, url: string): DependabotRow {
  const changed = a.state === 'open' ? a.created_at : (a.dismissed_at ?? a.fixed_at ?? a.auto_dismissed_at ?? a.updated_at);
  return {
    id: a.number,
    number: a.number,
    title: a.security_advisory.summary,
    url,
    severity: dependabotSeverity(a.security_vulnerability.severity ?? a.security_advisory.severity),
    reachability: null,
    dependencyScope: a.dependency.scope,
    dependencyRelationship: a.dependency.relationship ?? null,
    state: a.state,
    stateChangedAt: changed,
    closedReason: dependabotClosedReason(a),
    packageName: a.dependency.package.name,
    ecosystem: a.dependency.package.ecosystem,
    manifestPath: a.dependency.manifest_path,
    assignees: (a.assignees ?? []).map((u) => ({ login: u.login, avatarUrl: u.avatar_url })),
  };
}

/** Legacy secret list location text: `path:line` of the first location. */
export const locationDescription = (d: SecretLocationDetails | undefined): string | null => (d ? `${d.path}:${d.start_line}` : null);

export function secretRow(a: SecretScanningAlert): SecretRow {
  return {
    number: a.number,
    label: a.secret_type_display_name || a.secret_type,
    slug: a.secret_type,
    provider: a.provider ?? null,
    validity: a.validity,
    is_closed: a.state === 'resolved',
    resolution: (a.resolution as ResolutionType | null) ?? null,
    resolved_at: a.resolved_at,
    created_at: a.created_at,
    // Only what the API returns; requests ask for `hide_secret=true`, so this is normally absent.
    raw_secret: a.secret ?? null,
    publicly_leaked: Boolean(a.publicly_leaked),
    first_location_description: locationDescription(a.first_location_detected),
    assignee: a.assigned_to ? { login: a.assigned_to.login, avatarUrl: a.assigned_to.avatar_url } : null,
    push_protection_bypassed: Boolean(a.push_protection_bypassed),
  };
}

/** Code scanning row state text (`CodeScanning::AlertTableRowComponent#alert_state_label`). */
export function codeScanningStateLabel(a: CodeScanningAlert): string {
  if (a.state === 'fixed') return 'fixed';
  if (a.state === 'dismissed') return 'closed';
  return 'opened';
}

/** `reverse_truncate_path`: keep the end of a long path, prefixed with `…`. */
export function reverseTruncatePath(path: string, max: number): string {
  if (path.length <= max) return path;
  const parts = path.split('/');
  let out = parts.pop() ?? '';
  while (parts.length && out.length + (parts[parts.length - 1]?.length ?? 0) + 1 <= max) out = `${parts.pop()}/${out}`;
  return `…/${out}`;
}

/** Affected branches from the instances: one per ref, fixed only when every instance on it is fixed. */
export function affectedBranches(instances: CodeScanningInstance[], toPath: (branch: string) => string): AffectedBranch[] {
  const byRef = new Map<string, boolean>();
  for (const i of instances) {
    if (!i.ref.startsWith('refs/heads/')) continue;
    const name = shortRef(i.ref);
    byRef.set(name, (byRef.get(name) ?? true) && i.state === 'fixed');
  }
  return [...byRef].map(([name, fixed]) => ({ name, fixed, path: toPath(name) }));
}

/** Client-side order for the sorts REST cannot do. */
export function orderDependabotRows(rows: DependabotRow[], sort: string | null): DependabotRow[] {
  switch (sort) {
    case null:
    case 'most-important':
    case 'severity':
      return sortBySeverity(rows, (r) => r.severity, (r) => r.stateChangedAt);
    case 'manifest-path':
      return [...rows].sort((a, b) => a.manifestPath.localeCompare(b.manifestPath));
    case 'package-name':
      return [...rows].sort((a, b) => a.packageName.localeCompare(b.packageName));
    default:
      return rows;
  }
}

export type Enablement = 'enabled' | 'disabled' | 'needs_setup';

/** `SecurityOverviewView#indicators_for_display`. */
export function indicatorsForDisplay(state: Enablement): [string, 'success' | 'muted'] {
  switch (state) {
    case 'enabled':
      return ['Enabled', 'success'];
    case 'disabled':
      return ['Disabled', 'muted'];
    default:
      return ['Needs setup', 'muted'];
  }
}

/** Menu options for one qualifier: selecting the checked value clears it. */
export function qualifierOptions(query: string, key: string, values: { value: string; label: string }[], current: string | undefined): SecretFilterOption[] {
  return values.map(({ value, label }) => ({ label, checked: current === value, query: replaceQualifier(query, key, current === value ? undefined : value) }));
}
