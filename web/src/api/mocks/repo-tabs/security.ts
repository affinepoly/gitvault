/**
 * Dev mock routes for the Security tab (VITE_GITVAULT_MOCK=1): Dependabot, code
 * scanning and secret scanning alerts with their REST filters and PATCH
 * updates (gitvault-api-security is not mounted yet), repository security
 * advisories (no Rust route), the security settings checks, and a
 * `.github/SECURITY.md` (the root `SECURITY.md` still goes to the real contents API).
 * State is kept in memory so dismissing and reopening work in dev.
 */
import type { MockResponse, MockRoute } from '../../../mock';
import { json, notFound, paginate } from '../issues';
import type { CodeScanningAlert, DependabotAlert, SecretScanningAlert } from '../../security';
import { ADVISORIES, CODE_SCANNING_ALERTS, CODE_SCANNING_INSTANCES, DEPENDABOT_ALERTS, SECRET_ALERTS, SECRET_LOCATIONS, SECURITY_POLICY_MD, SEC_USERS } from './security-fixtures';

const R = String.raw`^/repos/([^/]+)/([^/]+)`;
const re = (s: string) => new RegExp(`${R}${s}$`);
const now = () => new Date().toISOString().replace(/\.\d{3}Z$/, 'Z');
const body = <T>(init?: RequestInit): T => JSON.parse(typeof init?.body === 'string' ? init.body : '{}') as T;
const list = (v: string | null) => (v ? v.split(',').map((s) => s.trim().toLowerCase()).filter(Boolean) : null);

const dependabot = structuredClone(DEPENDABOT_ALERTS);
const codeScanning = structuredClone(CODE_SCANNING_ALERTS);
const secrets = structuredClone(SECRET_ALERTS);

/** Put the requested owner/repo into the fixture URLs. */
function localize<T>(value: T, m: RegExpMatchArray): T {
  return JSON.parse(JSON.stringify(value).replaceAll('OWNER/REPO', `${m[1]}/${m[2]}`)) as T;
}

function sorted<T extends { created_at: string; updated_at: string | null }>(rows: T[], url: URL): T[] {
  const key = url.searchParams.get('sort') === 'updated' ? 'updated_at' : 'created_at';
  const asc = url.searchParams.get('direction') === 'asc';
  return [...rows].sort((a, b) => ((a[key] ?? '') < (b[key] ?? '') ? -1 : 1) * (asc ? 1 : -1));
}

export function filterDependabot(rows: DependabotAlert[], q: URLSearchParams): DependabotAlert[] {
  const state = list(q.get('state'));
  const sev = list(q.get('severity'));
  const eco = list(q.get('ecosystem'));
  const pkg = list(q.get('package'));
  const man = list(q.get('manifest'));
  const scope = q.get('scope');
  return rows.filter(
    (a) =>
      (!state || state.includes(a.state)) &&
      (!sev || sev.includes(a.security_vulnerability.severity) || (sev.includes('medium') && a.security_vulnerability.severity === 'moderate')) &&
      (!eco || eco.includes(a.dependency.package.ecosystem)) &&
      (!pkg || pkg.includes(a.dependency.package.name.toLowerCase())) &&
      (!man || man.includes(a.dependency.manifest_path.toLowerCase())) &&
      (!scope || a.dependency.scope === scope),
  );
}

export function filterCodeScanning(rows: CodeScanningAlert[], q: URLSearchParams): CodeScanningAlert[] {
  const state = q.get('state');
  const sev = list(q.get('severity'));
  const tool = q.get('tool_name');
  const ref = q.get('ref');
  return rows.filter(
    (a) =>
      (!state || (state === 'closed' ? a.state !== 'open' : a.state === state)) &&
      (!sev || sev.includes(a.rule.security_severity_level ?? '') || sev.includes(a.rule.severity ?? '')) &&
      (!tool || a.tool.name === tool) &&
      (!ref || (CODE_SCANNING_INSTANCES[a.number] ?? []).some((i) => i.ref === ref)),
  );
}

export function filterSecrets(rows: SecretScanningAlert[], q: URLSearchParams): SecretScanningAlert[] {
  const state = q.get('state');
  const types = list(q.get('secret_type'));
  const res = list(q.get('resolution'));
  const validity = list(q.get('validity'));
  return rows.filter(
    (a) =>
      (!state || a.state === state) &&
      (!types || types.includes(a.secret_type)) &&
      (!res || (a.resolution !== null && res.includes(a.resolution))) &&
      (!validity || validity.includes(a.validity)),
  );
}

/** Never hand a secret value to the browser, whatever the query says. */
const redact = (a: SecretScanningAlert): SecretScanningAlert => {
  const { secret: _secret, ...rest } = a;
  return rest;
};

const byNumber = <T extends { number: number }>(rows: T[], n: string | undefined) => rows.find((a) => a.number === Number(n));

function patchDependabot(m: RegExpMatchArray, init?: RequestInit): MockResponse {
  const a = byNumber(dependabot, m[3]);
  if (!a) return notFound();
  const b = body<{ state: string; dismissed_reason?: string; dismissed_comment?: string }>(init);
  if (b.state === 'dismissed') {
    if (!b.dismissed_reason) return json({ message: 'Validation Failed', documentation_url: 'https://docs.gitvault.com/rest', status: '422' }, 422);
    Object.assign(a, { state: 'dismissed', dismissed_reason: b.dismissed_reason, dismissed_comment: b.dismissed_comment ?? null, dismissed_at: now(), dismissed_by: SEC_USERS.affinepoly });
  } else if (b.state === 'open') {
    Object.assign(a, { state: 'open', dismissed_reason: null, dismissed_comment: null, dismissed_at: null, dismissed_by: null });
  }
  a.updated_at = now();
  return json(localize(a, m));
}

function patchCodeScanning(m: RegExpMatchArray, init?: RequestInit): MockResponse {
  const a = byNumber(codeScanning, m[3]);
  if (!a) return notFound();
  const b = body<{ state: string; dismissed_reason?: string; dismissed_comment?: string }>(init);
  if (b.state === 'dismissed') {
    Object.assign(a, { state: 'dismissed', dismissed_reason: b.dismissed_reason ?? null, dismissed_comment: b.dismissed_comment ?? null, dismissed_at: now(), dismissed_by: SEC_USERS.affinepoly });
  } else if (b.state === 'open') {
    Object.assign(a, { state: 'open', dismissed_reason: null, dismissed_comment: null, dismissed_at: null, dismissed_by: null });
  }
  a.updated_at = now();
  return json(localize(a, m));
}

function patchSecret(m: RegExpMatchArray, init?: RequestInit): MockResponse {
  const a = byNumber(secrets, m[3]);
  if (!a) return notFound();
  const b = body<{ state: string; resolution?: string; resolution_comment?: string }>(init);
  if (b.state === 'resolved') {
    Object.assign(a, { state: 'resolved', resolution: b.resolution ?? null, resolution_comment: b.resolution_comment ?? null, resolved_at: now(), resolved_by: SEC_USERS.affinepoly });
  } else if (b.state === 'open') {
    Object.assign(a, { state: 'open', resolution: null, resolution_comment: null, resolved_at: null, resolved_by: null });
  }
  a.updated_at = now();
  return json(localize(redact(a), m));
}

/** ASCII-only fixture, so `btoa` is enough. */
const policyContents = (m: RegExpMatchArray) => ({
  type: 'file',
  encoding: 'base64',
  name: 'SECURITY.md',
  path: '.github/SECURITY.md',
  size: SECURITY_POLICY_MD.length,
  content: btoa(SECURITY_POLICY_MD),
  html_url: `/${m[1]}/${m[2]}/blob/main/.github/SECURITY.md`,
});

export const securityMockRoutes: MockRoute[] = [
  { method: 'GET', path: re('/dependabot/alerts'), handler: (m, url) => paginate(localize(sorted(filterDependabot(dependabot, url.searchParams), url), m), url) },
  { method: 'GET', path: re(String.raw`/dependabot/alerts/(\d+)`), handler: (m) => (byNumber(dependabot, m[3]) ? json(localize(byNumber(dependabot, m[3]), m)) : notFound()) },
  { method: 'PATCH', path: re(String.raw`/dependabot/alerts/(\d+)`), handler: (m, _u, init) => patchDependabot(m, init) },

  { method: 'GET', path: re('/code-scanning/alerts'), handler: (m, url) => paginate(localize(sorted(filterCodeScanning(codeScanning, url.searchParams), url), m), url) },
  { method: 'GET', path: re(String.raw`/code-scanning/alerts/(\d+)`), handler: (m) => (byNumber(codeScanning, m[3]) ? json(localize(byNumber(codeScanning, m[3]), m)) : notFound()) },
  { method: 'PATCH', path: re(String.raw`/code-scanning/alerts/(\d+)`), handler: (m, _u, init) => patchCodeScanning(m, init) },
  { method: 'GET', path: re(String.raw`/code-scanning/alerts/(\d+)/instances`), handler: (m, url) => paginate(CODE_SCANNING_INSTANCES[Number(m[3])] ?? [], url) },

  { method: 'GET', path: re('/secret-scanning/alerts'), handler: (m, url) => paginate(localize(sorted(filterSecrets(secrets, url.searchParams), url).map(redact), m), url) },
  { method: 'GET', path: re(String.raw`/secret-scanning/alerts/(\d+)`), handler: (m) => (byNumber(secrets, m[3]) ? json(localize(redact(byNumber(secrets, m[3]) as SecretScanningAlert), m)) : notFound()) },
  { method: 'PATCH', path: re(String.raw`/secret-scanning/alerts/(\d+)`), handler: (m, _u, init) => patchSecret(m, init) },
  { method: 'GET', path: re(String.raw`/secret-scanning/alerts/(\d+)/locations`), handler: (m, url) => paginate(SECRET_LOCATIONS[Number(m[3])] ?? [], url) },

  { method: 'GET', path: re('/security-advisories'), handler: (m, url) => paginate(localize(ADVISORIES.filter((a) => !url.searchParams.get('state') || a.state === url.searchParams.get('state')), m), url, 100) },
  { method: 'GET', path: re('/security-advisories/(GHSA-[\\w-]+)'), handler: (m) => { const a = ADVISORIES.find((x) => x.ghsa_id === m[3]); return a ? json(localize(a, m)) : notFound(); } },

  { method: 'GET', path: re('/vulnerability-alerts'), handler: () => ({ status: 204 }) },
  { method: 'GET', path: re('/private-vulnerability-reporting'), handler: () => json({ enabled: true }) },
  { method: 'GET', path: re('/contents/\\.github/SECURITY\\.md'), handler: (m) => json(policyContents(m)) },
];
