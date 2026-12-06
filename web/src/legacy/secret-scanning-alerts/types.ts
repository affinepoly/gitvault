/**
 * Secret scanning list/show types, reduced from
 * /work/frontend/packages/secret-scanning-alerts/types/alert-types.ts and types/query.ts to the
 * fields the REST alert provides. `raw_secret` is never filled from the API in this app (requests
 * send `hide_secret=true`), so the token preview reads "No preview".
 */
export const ResolutionType = {
  FalsePositive: 'false_positive',
  WontFix: 'wont_fix',
  Revoked: 'revoked',
  UsedInTests: 'used_in_tests',
  PatternDeleted: 'pattern_deleted',
  PatternEdited: 'pattern_edited',
  Reopened: 'reopened',
} as const;
export type ResolutionType = (typeof ResolutionType)[keyof typeof ResolutionType];

export interface Alert {
  number: number;
  /** Secret type display name. */
  label: string;
  /** Secret type slug. */
  slug: string;
  provider: string | null;
  validity: 'active' | 'inactive' | 'unknown';
  is_closed: boolean;
  resolution: ResolutionType | null;
  resolved_at: string | null;
  created_at: string;
  raw_secret: string | null;
  publicly_leaked: boolean;
  first_location_description: string | null;
  assignee: { login: string; avatarUrl?: string } | null;
  push_protection_bypassed: boolean;
}

export interface FilterOption {
  label: string;
  query: string;
  checked: boolean;
}

export interface Repository {
  owner_display_login: string;
  name: string;
}
