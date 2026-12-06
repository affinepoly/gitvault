// Copied from /work/frontend/packages/code-scanning-shared/types/{rule-severity,security-severity}.ts (unchanged).
export const RuleSeverity = {
  None: 'none',
  Error: 'error',
  Warning: 'warning',
  Note: 'note',
  Nit: 'nit',
  Low: 'low',
  Medium: 'medium',
  High: 'high',
  Critical: 'critical',
  Failure: 'failure',
  Notice: 'notice',
} as const;

export type RuleSeverity = (typeof RuleSeverity)[keyof typeof RuleSeverity];

export const SecuritySeverity = {
  None: 'none',
  Low: 'low',
  Medium: 'medium',
  High: 'high',
  Critical: 'critical',
} as const;

export type SecuritySeverity = (typeof SecuritySeverity)[keyof typeof SecuritySeverity];
