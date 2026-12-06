/**
 * Typed client for the repository Security tab: Dependabot, code scanning and
 * secret scanning alerts (crates/api/gitvault-api-security, not mounted by
 * gitvault-server yet), repository security advisories (no Rust route yet,
 * mocked) and the SECURITY.md policy (served git contents).
 *
 * Shapes follow the legacy REST serializers (`dependabot_alert_dependency.rb`,
 * `code_scanning_alert_dependency.rb`, `secret_scanning_alert_dependency.rb`,
 * `repository_advisory_dependency.rb`). Secret scanning requests always send
 * `hide_secret=true`, so the API never returns the secret value to the browser.
 *
 * The list pages use the legacy search syntax (`is:open severity:high
 * package:lodash sort:newest`); `parseAlertQuery` and the `*Params` helpers
 * map it to the REST query parameters.
 */
import type { Client } from './client';
import { decodeBlob } from './client';
import { countItems, getPage, qs, repoBase, request, type Page, type Query } from './http';

export interface SecurityUser {
  login: string;
  id: number;
  avatar_url?: string;
  html_url?: string;
  type?: string;
}

// ---------------------------------------------------------------------------
// Dependabot

export type DependabotSeverity = 'low' | 'medium' | 'moderate' | 'high' | 'critical';
export type DependabotState = 'open' | 'dismissed' | 'fixed' | 'auto_dismissed';

export interface DependabotPackage {
  ecosystem: string;
  name: string;
}

export interface Cwe {
  cwe_id: string;
  name: string;
}

export interface SecurityAdvisoryBody {
  ghsa_id: string;
  cve_id: string | null;
  summary: string;
  description: string;
  severity: DependabotSeverity;
  identifiers?: { type: string; value: string }[];
  references?: { url: string }[];
  published_at?: string;
  updated_at?: string;
  withdrawn_at?: string | null;
  cvss?: { score: number | null; vector_string: string | null } | null;
  cwes?: Cwe[];
  epss?: { percentage: number; percentile: number }[] | null;
}

export interface DependabotAlert {
  number: number;
  state: DependabotState;
  dependency: {
    package: DependabotPackage;
    manifest_path: string;
    scope: 'development' | 'runtime' | null;
    relationship?: 'direct' | 'transitive' | 'unknown' | null;
  };
  security_advisory: SecurityAdvisoryBody;
  security_vulnerability: {
    package: DependabotPackage;
    severity: DependabotSeverity;
    vulnerable_version_range: string;
    first_patched_version: { identifier: string } | null;
  };
  url: string;
  html_url: string;
  created_at: string;
  updated_at: string;
  dismissed_at: string | null;
  dismissed_by: SecurityUser | null;
  dismissed_reason: string | null;
  dismissed_comment: string | null;
  fixed_at: string | null;
  auto_dismissed_at?: string | null;
  assignees?: SecurityUser[];
}

export interface DependabotUpdate {
  state: 'dismissed' | 'open';
  dismissed_reason?: 'fix_started' | 'inaccurate' | 'no_bandwidth' | 'not_used' | 'tolerable_risk';
  dismissed_comment?: string;
}

// ---------------------------------------------------------------------------
// Code scanning

export type CodeScanningState = 'open' | 'dismissed' | 'fixed';

export interface CodeScanningInstance {
  ref: string;
  analysis_key: string;
  environment: string;
  category: string;
  state: CodeScanningState;
  commit_sha: string;
  message: { text: string };
  location: { path: string; start_line: number; end_line: number; start_column: number; end_column: number };
  classifications: string[];
  html_url?: string;
}

export interface CodeScanningAlert {
  number: number;
  created_at: string;
  updated_at: string | null;
  url: string;
  html_url: string;
  instances_url: string;
  state: CodeScanningState;
  fixed_at: string | null;
  dismissed_by: SecurityUser | null;
  dismissed_at: string | null;
  dismissed_reason: string | null;
  dismissed_comment: string | null;
  rule: {
    id: string;
    severity: 'none' | 'note' | 'warning' | 'error' | null;
    security_severity_level: 'low' | 'medium' | 'high' | 'critical' | null;
    description: string;
    name: string;
    full_description?: string;
    tags: string[] | null;
    help?: string | null;
    help_uri?: string | null;
  };
  tool: { name: string; guid: string | null; version: string | null };
  most_recent_instance: CodeScanningInstance;
  assignees?: SecurityUser[];
}

export interface CodeScanningUpdate {
  state: 'open' | 'dismissed';
  dismissed_reason?: 'false positive' | "won't fix" | 'used in tests';
  dismissed_comment?: string;
}

// ---------------------------------------------------------------------------
// Secret scanning

export type SecretState = 'open' | 'resolved';
export type SecretResolution = 'false_positive' | 'wont_fix' | 'revoked' | 'used_in_tests' | 'pattern_deleted' | 'pattern_edited';

export interface SecretLocationDetails {
  path: string;
  start_line: number;
  end_line: number;
  start_column: number;
  end_column: number;
  blob_sha: string;
  blob_url?: string;
  commit_sha: string;
  commit_url?: string;
}

export interface SecretScanningAlert {
  number: number;
  created_at: string;
  updated_at: string | null;
  url: string;
  html_url: string;
  locations_url: string;
  state: SecretState;
  secret_type: string;
  secret_type_display_name: string;
  provider?: string | null;
  validity: 'active' | 'inactive' | 'unknown';
  multi_repo?: boolean;
  /** Only present when the server chooses to return it; we always ask with `hide_secret=true`. */
  secret?: string;
  first_location_detected?: SecretLocationDetails;
  publicly_leaked?: boolean;
  resolution: SecretResolution | null;
  resolved_by: SecurityUser | null;
  resolved_at: string | null;
  resolution_comment: string | null;
  push_protection_bypassed: boolean | null;
  push_protection_bypassed_by: SecurityUser | null;
  push_protection_bypassed_at: string | null;
  assigned_to?: SecurityUser | null;
}

export interface SecretLocation {
  type: 'commit' | string;
  details: SecretLocationDetails;
}

export interface SecretScanningUpdate {
  state: SecretState;
  resolution?: 'false_positive' | 'wont_fix' | 'revoked' | 'used_in_tests';
  resolution_comment?: string;
}

// ---------------------------------------------------------------------------
// Repository security advisories

export type AdvisoryState = 'published' | 'closed' | 'withdrawn' | 'draft' | 'triage';

export interface RepositoryAdvisory {
  ghsa_id: string;
  cve_id: string | null;
  url: string;
  html_url: string;
  summary: string;
  description: string | null;
  severity: 'critical' | 'high' | 'medium' | 'low' | null;
  author: SecurityUser | null;
  publisher: SecurityUser | null;
  identifiers: { type: string; value: string }[];
  state: AdvisoryState;
  created_at: string;
  updated_at: string;
  published_at: string | null;
  closed_at: string | null;
  withdrawn_at: string | null;
  vulnerabilities:
    | {
        package: { ecosystem: string; name: string | null } | null;
        vulnerable_version_range: string | null;
        patched_versions: string | null;
        vulnerable_functions: string[] | null;
      }[]
    | null;
  cvss: { vector_string: string | null; score: number | null } | null;
  cwes: Cwe[] | null;
  credits: { login: string; type: string }[] | null;
  credits_detailed?: { user: SecurityUser; type: string; state: string }[] | null;
}

// ---------------------------------------------------------------------------
// Query syntax (legacy search bars)

export interface AlertQuery {
  /** `is:open` / `is:closed`; open when absent. */
  state: 'open' | 'closed';
  /** Other qualifiers, lower-cased keys, comma-separated values split. */
  filters: Record<string, string[]>;
  sort: string | null;
  /** Free text (not a qualifier). */
  text: string;
}

const QUALIFIER = /(-?[\w.#-]+):("[^"]*"|\S+)|"[^"]*"|\S+/g;
const unquote = (v: string) => (v.length > 1 && v.startsWith('"') && v.endsWith('"') ? v.slice(1, -1) : v);

export function parseAlertQuery(query: string): AlertQuery {
  const out: AlertQuery = { state: 'open', filters: {}, sort: null, text: '' };
  const text: string[] = [];
  for (const m of query.matchAll(QUALIFIER)) {
    if (m[1] === undefined) {
      text.push(unquote(m[0]));
      continue;
    }
    const key = m[1].toLowerCase();
    const values = unquote(m[2] ?? '')
      .split(',')
      .map((v) => unquote(v.trim()))
      .filter(Boolean);
    if (key === 'is') {
      for (const v of values) if (v === 'open' || v === 'closed') out.state = v;
    } else if (key === 'sort') {
      out.sort = values[0] ?? null;
    } else {
      out.filters[key] = [...(out.filters[key] ?? []), ...values];
    }
  }
  out.text = text.join(' ');
  return out;
}

/** Quote a qualifier value when it contains spaces or commas (legacy `escapeString`). */
const quote = (v: string) => (/[\s,"]/.test(v) ? `"${v.replace(/"/g, '')}"` : v);

/** Build a query string back from its parts (stable order: is, filters, sort, text). */
export function formatAlertQuery(q: AlertQuery): string {
  const parts = [`is:${q.state}`];
  for (const [k, vs] of Object.entries(q.filters)) if (vs.length) parts.push(`${k}:${vs.map(quote).join(',')}`);
  if (q.sort) parts.push(`sort:${q.sort}`);
  if (q.text) parts.push(q.text);
  return parts.join(' ');
}

/** Legacy `replaceQualifier`: set (or with `undefined`, remove) one qualifier. */
export function replaceQualifier(query: string, key: string, values: string[] | string | undefined): string {
  const q = parseAlertQuery(query);
  const k = key.toLowerCase();
  if (k === 'is') {
    const v = Array.isArray(values) ? values[0] : values;
    q.state = v === 'closed' ? 'closed' : 'open';
  } else if (k === 'sort') q.sort = (Array.isArray(values) ? values[0] : values) ?? null;
  else if (values === undefined || (Array.isArray(values) && values.length === 0)) delete q.filters[k];
  else q.filters[k] = Array.isArray(values) ? values : [values];
  return formatAlertQuery(q);
}

const csv = (vs: string[] | undefined) => (vs && vs.length ? vs.join(',') : undefined);

/** Dependabot list sort options (legacy AlertSortMenu) → REST `sort` + `direction`. */
export function dependabotSort(sort: string | null): { sort?: string; direction?: string } {
  switch (sort) {
    case 'newest':
      return { sort: 'created', direction: 'desc' };
    case 'oldest':
      return { sort: 'created', direction: 'asc' };
    case 'epss-percentage':
      return { sort: 'epss_percentage', direction: 'desc' };
    default:
      return {};
  }
}

export const DEPENDABOT_CLOSED_STATES = 'dismissed,fixed,auto_dismissed';

/** REST parameters for `GET /repos/{o}/{r}/dependabot/alerts` from a legacy query. */
export function dependabotParams(query: string): Query {
  const q = parseAlertQuery(query);
  const f = q.filters;
  // `resolution:` (Closed as) narrows the closed states: fixed, auto-dismissed, or a dismissal reason.
  let state = q.state === 'open' ? 'open' : DEPENDABOT_CLOSED_STATES;
  if (q.state === 'closed' && f.resolution?.length) {
    const s = new Set<string>();
    for (const r of f.resolution) s.add(r === 'fixed' ? 'fixed' : r === 'auto-dismissed' ? 'auto_dismissed' : 'dismissed');
    state = [...s].join(',');
  }
  return {
    state,
    severity: csv(f.severity?.map((s) => (s === 'medium' ? 'medium' : s))),
    ecosystem: csv(f.ecosystem),
    package: csv(f.package),
    manifest: csv(f.manifest),
    scope: csv(f.scope),
    ...dependabotSort(q.sort),
  };
}

/** REST parameters for code scanning alerts. */
export function codeScanningParams(query: string): Query {
  const q = parseAlertQuery(query);
  const f = q.filters;
  let state: string = q.state === 'open' ? 'open' : 'closed';
  if (q.state === 'closed' && f.resolution?.length === 1) state = f.resolution[0] === 'fixed' ? 'fixed' : 'dismissed';
  return {
    state,
    severity: csv(f.severity),
    tool_name: f.tool?.[0],
    ref: f.branch?.[0] ? `refs/heads/${f.branch[0]}` : undefined,
    sort: q.sort === 'updated' ? 'updated' : 'created',
    direction: q.sort === 'oldest' ? 'asc' : 'desc',
  };
}

/** REST parameters for secret scanning alerts (always with `hide_secret=true`). */
export function secretScanningParams(query: string): Query {
  const q = parseAlertQuery(query);
  const f = q.filters;
  return {
    state: q.state === 'open' ? 'open' : 'resolved',
    secret_type: csv(f.secret_type),
    resolution: csv(f.resolution?.map((r) => r.replace(/-/g, '_'))),
    validity: csv(f.validity),
    sort: q.sort === 'updated-desc' || q.sort === 'updated-asc' ? 'updated' : 'created',
    direction: q.sort === 'created-asc' || q.sort === 'updated-asc' ? 'asc' : 'desc',
    hide_secret: true,
  };
}

// ---------------------------------------------------------------------------
// Severity helpers

const SEVERITY_RANK: Record<string, number> = { critical: 4, high: 3, moderate: 2, medium: 2, low: 1, error: 3, warning: 2, note: 1 };

/** Higher is worse; unknown severities rank 0. */
export const severityRank = (s: string | null | undefined): number => (s ? (SEVERITY_RANK[s.toLowerCase()] ?? 0) : 0);

/** Legacy "Most important" / "Severity" order: worst first, then newest. */
export function sortBySeverity<T>(rows: T[], severity: (t: T) => string | null | undefined, created: (t: T) => string): T[] {
  return [...rows].sort((a, b) => severityRank(severity(b)) - severityRank(severity(a)) || created(b).localeCompare(created(a)));
}

/** Code scanning: the security severity wins over the rule severity (legacy AlertSeverityComponent). */
export const codeScanningSeverity = (a: CodeScanningAlert): string => a.rule.security_severity_level ?? a.rule.severity ?? 'none';

/** CWE numbers from code scanning rule tags (`external/cwe/cwe-079` → 79). */
export function cweNumbers(tags: string[] | null | undefined): number[] {
  const out: number[] = [];
  for (const t of tags ?? []) {
    const m = /^external\/cwe\/cwe-0*(\d+)$/i.exec(t);
    if (m) out.push(Number(m[1]));
  }
  return out;
}

/** Facet counts for the filter menus, from the loaded alerts. */
export function facetCounts<T>(rows: T[], value: (t: T) => string | null | undefined): { value: string; count: number }[] {
  const m = new Map<string, number>();
  for (const r of rows) {
    const v = value(r);
    if (v) m.set(v, (m.get(v) ?? 0) + 1);
  }
  return [...m.entries()].map(([v, count]) => ({ value: v, count })).sort((a, b) => b.count - a.count || a.value.localeCompare(b.value));
}

// ---------------------------------------------------------------------------
// Requests

export interface AlertPage<T> extends Page<T> {
  open: number;
  closed: number;
}

const PER_PAGE = 25;

async function alertPage<T>(api: Client, path: string, params: Query, openParams: Query, closedParams: Query, page: number): Promise<AlertPage<T>> {
  const [items, open, closed] = await Promise.all([
    getPage<T>(api, path + qs({ ...params, per_page: PER_PAGE, page })),
    countItems(api, path, openParams).catch(() => 0),
    countItems(api, path, closedParams).catch(() => 0),
  ]);
  return { ...items, open, closed };
}

export function listDependabotAlerts(api: Client, owner: string, repo: string, query: string, page = 1): Promise<AlertPage<DependabotAlert>> {
  const params = dependabotParams(query);
  const base = { ...params, state: undefined };
  return alertPage(api, `${repoBase(owner, repo)}/dependabot/alerts`, params, { ...base, state: 'open' }, { ...base, state: DEPENDABOT_CLOSED_STATES }, page);
}
export const getDependabotAlert = (api: Client, owner: string, repo: string, n: number) =>
  api.get<DependabotAlert>(`${repoBase(owner, repo)}/dependabot/alerts/${n}`);
export const updateDependabotAlert = async (api: Client, owner: string, repo: string, n: number, body: DependabotUpdate) =>
  (await request<DependabotAlert>(api, 'PATCH', `${repoBase(owner, repo)}/dependabot/alerts/${n}`, body)).data;

export function listCodeScanningAlerts(api: Client, owner: string, repo: string, query: string, page = 1): Promise<AlertPage<CodeScanningAlert>> {
  const params = codeScanningParams(query);
  const base = { ...params, state: undefined };
  return alertPage(api, `${repoBase(owner, repo)}/code-scanning/alerts`, params, { ...base, state: 'open' }, { ...base, state: 'closed' }, page);
}
export const getCodeScanningAlert = (api: Client, owner: string, repo: string, n: number) =>
  api.get<CodeScanningAlert>(`${repoBase(owner, repo)}/code-scanning/alerts/${n}`);
export const listCodeScanningInstances = (api: Client, owner: string, repo: string, n: number) =>
  api.get<CodeScanningInstance[]>(`${repoBase(owner, repo)}/code-scanning/alerts/${n}/instances?per_page=100`);
export const updateCodeScanningAlert = async (api: Client, owner: string, repo: string, n: number, body: CodeScanningUpdate) =>
  (await request<CodeScanningAlert>(api, 'PATCH', `${repoBase(owner, repo)}/code-scanning/alerts/${n}`, body)).data;

export function listSecretScanningAlerts(api: Client, owner: string, repo: string, query: string, page = 1): Promise<AlertPage<SecretScanningAlert>> {
  const params = secretScanningParams(query);
  const base = { ...params, state: undefined, resolution: undefined };
  return alertPage(api, `${repoBase(owner, repo)}/secret-scanning/alerts`, params, { ...base, state: 'open' }, { ...base, state: 'resolved' }, page);
}
export const getSecretScanningAlert = (api: Client, owner: string, repo: string, n: number) =>
  api.get<SecretScanningAlert>(`${repoBase(owner, repo)}/secret-scanning/alerts/${n}?hide_secret=true`);
export const listSecretLocations = (api: Client, owner: string, repo: string, n: number) =>
  api.get<SecretLocation[]>(`${repoBase(owner, repo)}/secret-scanning/alerts/${n}/locations?per_page=100`);
export const updateSecretScanningAlert = async (api: Client, owner: string, repo: string, n: number, body: SecretScanningUpdate) =>
  (await request<SecretScanningAlert>(api, 'PATCH', `${repoBase(owner, repo)}/secret-scanning/alerts/${n}?hide_secret=true`, body)).data;

export const listAdvisories = (api: Client, owner: string, repo: string, state?: AdvisoryState) =>
  api.get<RepositoryAdvisory[]>(`${repoBase(owner, repo)}/security-advisories${qs({ state, per_page: 100 })}`);
export const getAdvisory = (api: Client, owner: string, repo: string, ghsa: string) =>
  api.get<RepositoryAdvisory>(`${repoBase(owner, repo)}/security-advisories/${encodeURIComponent(ghsa)}`);

/** Total open alerts of one kind; null when the endpoint is not served. */
export async function openAlertCount(api: Client, owner: string, repo: string, kind: 'dependabot' | 'code-scanning' | 'secret-scanning'): Promise<number | null> {
  try {
    return await countItems(api, `${repoBase(owner, repo)}/${kind}/alerts`, kind === 'secret-scanning' ? { state: 'open', hide_secret: true } : { state: 'open' });
  } catch {
    return null;
  }
}

/** `GET .../vulnerability-alerts`: 204 enabled, 404 disabled (or not served). */
export async function vulnerabilityAlertsEnabled(api: Client, owner: string, repo: string): Promise<boolean> {
  try {
    await request(api, 'GET', `${repoBase(owner, repo)}/vulnerability-alerts`);
    return true;
  } catch {
    return false;
  }
}

/** `GET .../private-vulnerability-reporting` → `{enabled}`; false when not served. */
export async function privateVulnerabilityReporting(api: Client, owner: string, repo: string): Promise<boolean> {
  try {
    return (await api.get<{ enabled: boolean }>(`${repoBase(owner, repo)}/private-vulnerability-reporting`)).enabled;
  } catch {
    return false;
  }
}

/** Where legacy looks for a security policy, in order (`SecurityPolicy::PATHS`). */
export const SECURITY_POLICY_PATHS = ['SECURITY.md', '.github/SECURITY.md', 'docs/SECURITY.md'];

export interface SecurityPolicy {
  path: string;
  text: string;
  html_url?: string;
}

/** The repository's SECURITY.md from the contents API, or null when there is none. */
export async function securityPolicy(api: Client, owner: string, repo: string): Promise<SecurityPolicy | null> {
  for (const path of SECURITY_POLICY_PATHS) {
    try {
      const c = await api.get<{ type: string; path: string; content?: string; encoding?: string; html_url?: string }>(
        `${repoBase(owner, repo)}/contents/${path.split('/').map(encodeURIComponent).join('/')}`,
      );
      if (c.type !== 'file' || !c.content) continue;
      const text = c.encoding === 'base64' ? decodeBlob(c.content) : c.content;
      if (text !== null) return { path: c.path, text, html_url: c.html_url };
    } catch {
      /* try the next location */
    }
  }
  return null;
}
