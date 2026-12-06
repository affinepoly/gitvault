/**
 * Row and payload types of the Dependabot alert list. The legacy
 * /work/frontend/packages/dependabot-alert-list/types/alert-types.ts was not in the dump;
 * reconstructed from the props the components read. The view maps REST alerts to these.
 */
export type DependabotAlertSeverity = 'critical' | 'high' | 'moderate' | 'low';
export type DependabotAlertState = 'open' | 'closed';
export type DependabotAlertReachability = 'reachable' | 'potentially_reachable' | 'unreachable' | 'unavailable';
export type DependabotAlertSort = 'most-important' | 'newest' | 'oldest' | 'severity' | 'epss-percentage' | 'manifest-path' | 'package-name';

export interface DependabotAlertListRepository {
  ownerLogin: string;
  name: string;
  /** In-app path of the list page (`/{owner}/{repo}/security/dependabot`). */
  listPath: string;
}

export interface DependabotAlertAssignee {
  login: string;
  avatarUrl?: string;
}

export interface DependabotAlert {
  id: number;
  number: number;
  title: string;
  /** In-app path of the alert page. */
  url: string;
  severity: DependabotAlertSeverity | null;
  reachability?: DependabotAlertReachability | null;
  dependencyScope: 'development' | 'runtime' | null;
  dependencyRelationship: 'direct' | 'transitive' | 'unknown' | null;
  state: 'open' | 'dismissed' | 'fixed' | 'auto_dismissed';
  stateChangedAt: string;
  closedReason: string | null;
  packageName: string;
  ecosystem: string;
  manifestPath: string;
  assignees: DependabotAlertAssignee[];
}

export interface FilterOption {
  id: string;
  label: string;
  count: number;
}

export type DependabotAlertFilter = 'closedAs' | 'ecosystem' | 'manifest' | 'package' | 'severity';
