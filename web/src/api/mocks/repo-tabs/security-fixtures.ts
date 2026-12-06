/**
 * Fixtures for the Security tab mocks. Shapes follow the legacy REST serializers.
 * No real secrets: the secret scanning fixtures never carry a `secret` value
 * (the client always asks with `hide_secret=true`).
 */
import type { CodeScanningAlert, CodeScanningInstance, DependabotAlert, RepositoryAdvisory, SecretLocation, SecretScanningAlert, SecurityUser } from '../../security';

const user = (login: string, id: number, type = 'User'): SecurityUser => ({ login, id, type, avatar_url: '', html_url: `/${login}` });
export const SEC_USERS = {
  affinepoly: user('affinepoly', 1),
  alice: user('alice-chen', 2),
  dana: user('dana-ramos', 3),
  dependabot: user('dependabot[bot]', 49699333, 'Bot'),
};

const daysAgo = (d: number, h = 0) => new Date(Date.UTC(2026, 11, 6, 12 - h) - d * 86400000).toISOString().replace(/\.\d{3}Z$/, 'Z');

type DepSeed = {
  n: number;
  pkg: string;
  eco: string;
  manifest: string;
  sev: DependabotAlert['security_vulnerability']['severity'];
  summary: string;
  range: string;
  patched: string | null;
  ghsa: string;
  cve: string | null;
  cwes: { cwe_id: string; name: string }[];
  state?: DependabotAlert['state'];
  scope?: 'development' | 'runtime';
  relationship?: 'direct' | 'transitive';
  age: number;
  reason?: string;
  score?: number;
};

const DEP_SEEDS: DepSeed[] = [
  { n: 14, pkg: 'tokio', eco: 'rust', manifest: 'Cargo.lock', sev: 'high', summary: 'Data race when sending and receiving after closing a oneshot channel', range: '>= 1.0.0, < 1.38.2', patched: '1.38.2', ghsa: 'GHSA-rr8g-9fpq-6wmg', cve: 'CVE-2025-31234', cwes: [{ cwe_id: 'CWE-362', name: 'Concurrent Execution using Shared Resource with Improper Synchronization' }], relationship: 'transitive', age: 1, score: 7.5 },
  { n: 13, pkg: 'vite', eco: 'npm', manifest: 'web/package-lock.json', sev: 'moderate', summary: 'Vite dev server allows reading arbitrary files with `?raw??`', range: '>= 8.0.0, < 8.4.2', patched: '8.4.2', ghsa: 'GHSA-x574-m823-4x7w', cve: 'CVE-2025-30208', cwes: [{ cwe_id: 'CWE-200', name: 'Exposure of Sensitive Information to an Unauthorized Actor' }], scope: 'development', relationship: 'direct', age: 2, score: 5.3 },
  { n: 12, pkg: 'openssl', eco: 'rust', manifest: 'Cargo.lock', sev: 'critical', summary: 'Use-after-free in `Md::fetch` and `Cipher::fetch`', range: '>= 0.10.39, < 0.10.70', patched: '0.10.70', ghsa: 'GHSA-rpmj-rpgj-qmpm', cve: 'CVE-2025-24898', cwes: [{ cwe_id: 'CWE-416', name: 'Use After Free' }], relationship: 'transitive', age: 4, score: 9.1 },
  { n: 11, pkg: 'react-router', eco: 'npm', manifest: 'web/package-lock.json', sev: 'high', summary: 'Pre-render data spoofing on React Router framework mode', range: '>= 7.0.0, < 7.5.2', patched: '7.5.2', ghsa: 'GHSA-cpj6-fhp6-mr6j', cve: 'CVE-2025-43865', cwes: [{ cwe_id: 'CWE-345', name: 'Insufficient Verification of Data Authenticity' }], relationship: 'transitive', age: 6, score: 8.2 },
  { n: 10, pkg: 'rustls-webpki', eco: 'rust', manifest: 'Cargo.lock', sev: 'low', summary: 'CPU denial of service in certificate path building', range: '< 0.101.4', patched: '0.101.4', ghsa: 'GHSA-fh2r-99q2-6mmg', cve: null, cwes: [{ cwe_id: 'CWE-400', name: 'Uncontrolled Resource Consumption' }], age: 9, score: 3.7 },
  { n: 9, pkg: 'esbuild', eco: 'npm', manifest: 'web/package-lock.json', sev: 'moderate', summary: 'esbuild enables any website to send any requests to the development server', range: '<= 0.24.2', patched: '0.25.0', ghsa: 'GHSA-67mh-4wv8-2f99', cve: null, cwes: [{ cwe_id: 'CWE-346', name: 'Origin Validation Error' }], scope: 'development', age: 12, state: 'fixed', score: 5.3 },
  { n: 8, pkg: 'h2', eco: 'rust', manifest: 'Cargo.lock', sev: 'high', summary: 'Degradation of service in h2 servers with CONTINUATION Flood', range: '< 0.4.4', patched: '0.4.4', ghsa: 'GHSA-q6cp-qfwq-4gcv', cve: null, cwes: [{ cwe_id: 'CWE-770', name: 'Allocation of Resources Without Limits or Throttling' }], age: 20, state: 'dismissed', reason: 'tolerable_risk', score: 7.5 },
  { n: 7, pkg: 'nanoid', eco: 'npm', manifest: 'web/package-lock.json', sev: 'moderate', summary: 'Predictable results in nanoid generation when given non-integer values', range: '< 3.3.8', patched: '3.3.8', ghsa: 'GHSA-mwcw-c2x4-8c55', cve: 'CVE-2024-55565', cwes: [{ cwe_id: 'CWE-835', name: "Loop with Unreachable Exit Condition ('Infinite Loop')" }], scope: 'development', age: 31, state: 'auto_dismissed', score: 4.3 },
];

const API = 'http://127.0.0.1:8080/repos/OWNER/REPO';

export const DEPENDABOT_ALERTS: DependabotAlert[] = DEP_SEEDS.map((s) => {
  const state = s.state ?? 'open';
  const advisory = {
    ghsa_id: s.ghsa,
    cve_id: s.cve,
    summary: s.summary,
    description: `### Impact\n\n${s.summary}. Applications that depend on \`${s.pkg}\` in the affected range are exposed.\n\n### Patches\n\n${s.patched ? `The problem is fixed in version \`${s.patched}\`. Upgrade to it or later.` : 'No patched version is available yet.'}\n\n### Workarounds\n\nNone known.\n\n### References\n\n- ${s.ghsa}`,
    severity: s.sev,
    identifiers: [{ type: 'GHSA', value: s.ghsa }, ...(s.cve ? [{ type: 'CVE', value: s.cve }] : [])],
    references: [{ url: `https://gitvault.com/advisories/${s.ghsa}` }],
    published_at: daysAgo(s.age + 3),
    updated_at: daysAgo(s.age + 1),
    withdrawn_at: null,
    cvss: { score: s.score ?? null, vector_string: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H' },
    cwes: s.cwes,
  };
  return {
    number: s.n,
    state,
    dependency: { package: { ecosystem: s.eco, name: s.pkg }, manifest_path: s.manifest, scope: s.scope ?? 'runtime', relationship: s.relationship ?? null },
    security_advisory: advisory,
    security_vulnerability: { package: { ecosystem: s.eco, name: s.pkg }, severity: s.sev, vulnerable_version_range: s.range, first_patched_version: s.patched ? { identifier: s.patched } : null },
    url: `${API}/dependabot/alerts/${s.n}`,
    html_url: `/OWNER/REPO/security/dependabot/${s.n}`,
    created_at: daysAgo(s.age),
    updated_at: daysAgo(Math.max(0, s.age - 1)),
    dismissed_at: state === 'dismissed' ? daysAgo(s.age - 2) : null,
    dismissed_by: state === 'dismissed' ? SEC_USERS.affinepoly : null,
    dismissed_reason: state === 'dismissed' ? (s.reason ?? null) : null,
    dismissed_comment: state === 'dismissed' ? 'Only reachable from the internal admin listener.' : null,
    fixed_at: state === 'fixed' ? daysAgo(s.age - 3) : null,
    auto_dismissed_at: state === 'auto_dismissed' ? daysAgo(s.age - 1) : null,
    assignees: s.n === 12 ? [SEC_USERS.alice] : [],
  };
});

type CodeSeed = {
  n: number;
  rule: string;
  name: string;
  desc: string;
  sev: CodeScanningAlert['rule']['severity'];
  sec: CodeScanningAlert['rule']['security_severity_level'];
  path: string;
  line: number;
  message: string;
  tags: string[];
  state?: CodeScanningAlert['state'];
  age: number;
  tool?: string;
  reason?: string;
  classifications?: string[];
};

const CODE_SEEDS: CodeSeed[] = [
  { n: 21, rule: 'js/xss-through-dom', name: 'DOM text reinterpreted as HTML', desc: 'DOM text reinterpreted as HTML', sev: 'warning', sec: 'medium', path: 'web/src/legacy/markdown-viewer/MarkdownViewer.tsx', line: 88, message: 'DOM text is reinterpreted as HTML without escaping meta-characters.', tags: ['security', 'external/cwe/cwe-079', 'external/cwe/cwe-116'], age: 1 },
  { n: 20, rule: 'rust/cleartext-logging', name: 'Cleartext logging of sensitive information', desc: 'Cleartext logging of sensitive information', sev: 'error', sec: 'high', path: 'crates/api/gitvault-api/src/auth/token.rs', line: 142, message: 'This operation writes a token to a log file.', tags: ['security', 'external/cwe/cwe-312', 'external/cwe/cwe-359', 'external/cwe/cwe-532'], age: 2 },
  { n: 19, rule: 'rust/sql-injection', name: 'Database query built from user-controlled sources', desc: 'Database query built from user-controlled sources', sev: 'error', sec: 'critical', path: 'crates/store/gitvault-store-mysql/src/search.rs', line: 57, message: 'This query depends on a user-provided value.', tags: ['security', 'external/cwe/cwe-089'], age: 3 },
  { n: 18, rule: 'js/unused-local-variable', name: 'Unused variable, import, function or class', desc: 'Unused variable, import, function or class', sev: 'note', sec: null, path: 'web/scripts/screenshots.mjs', line: 12, message: 'Unused import path.', tags: ['maintainability', 'useless-code'], age: 5, classifications: ['Test'] },
  { n: 17, rule: 'actions/missing-workflow-permissions', name: 'Workflow does not contain permissions', desc: 'Workflow does not contain permissions', sev: 'warning', sec: 'medium', path: '.gitvault/workflows/ci.yml', line: 9, message: 'Actions job or workflow does not limit the permissions of the GITVAULT_TOKEN.', tags: ['security', 'external/cwe/cwe-275'], age: 8 },
  { n: 16, rule: 'rust/hard-coded-cryptographic-value', name: 'Hard-coded cryptographic value', desc: 'Hard-coded cryptographic value', sev: 'warning', sec: 'high', path: 'crates/core/gitvault-core/tests/hmac.rs', line: 23, message: 'This hard-coded value is used as a key.', tags: ['security', 'external/cwe/cwe-321'], age: 15, state: 'dismissed', reason: 'used in tests', classifications: ['Test'] },
  { n: 15, rule: 'js/regex/missing-regexp-anchor', name: 'Missing regular expression anchor', desc: 'Missing regular expression anchor', sev: 'warning', sec: 'medium', path: 'web/src/app/paths.ts', line: 61, message: 'This regular expression has an unanchored alternative.', tags: ['security', 'external/cwe/cwe-020'], age: 22, state: 'fixed' },
];

export const CODE_SCANNING_INSTANCES: Record<number, CodeScanningInstance[]> = {};

export const CODE_SCANNING_ALERTS: CodeScanningAlert[] = CODE_SEEDS.map((s) => {
  const state = s.state ?? 'open';
  const instance = (ref: string, st = state): CodeScanningInstance => ({
    ref,
    analysis_key: '.gitvault/workflows/codeql.yml:analyze',
    environment: '{"language":"' + (s.path.endsWith('.rs') ? 'rust' : s.path.endsWith('.yml') ? 'actions' : 'javascript-typescript') + '"}',
    category: '/language:' + (s.path.endsWith('.rs') ? 'rust' : 'javascript-typescript'),
    state: st,
    commit_sha: 'f3a9c2d81b7e4f60a5d2c9e8b1a7f3d4c6e5b2a1',
    message: { text: s.message },
    location: { path: s.path, start_line: s.line, end_line: s.line, start_column: 5, end_column: 40 },
    classifications: s.classifications ?? [],
  });
  CODE_SCANNING_INSTANCES[s.n] = [instance('refs/heads/main'), ...(s.n % 2 ? [instance('refs/heads/release/0.4')] : [])];
  return {
    number: s.n,
    created_at: daysAgo(s.age),
    updated_at: daysAgo(Math.max(0, s.age - 1)),
    url: `${API}/code-scanning/alerts/${s.n}`,
    html_url: `/OWNER/REPO/security/code-scanning/${s.n}`,
    instances_url: `${API}/code-scanning/alerts/${s.n}/instances`,
    state,
    fixed_at: state === 'fixed' ? daysAgo(s.age - 4) : null,
    dismissed_by: state === 'dismissed' ? SEC_USERS.dana : null,
    dismissed_at: state === 'dismissed' ? daysAgo(s.age - 2) : null,
    dismissed_reason: state === 'dismissed' ? (s.reason ?? null) : null,
    dismissed_comment: state === 'dismissed' ? 'Test fixture key, never deployed.' : null,
    rule: {
      id: s.rule,
      severity: s.sev,
      security_severity_level: s.sec,
      description: s.desc,
      name: s.rule,
      full_description: `${s.desc}.`,
      tags: s.tags,
      help: `# ${s.name}\n\n${s.message} An attacker who controls the input can change how the program behaves.\n\n## Recommendation\n\nValidate or escape the value before it reaches the sink, or use an API that does so.\n\n## Example\n\n\`\`\`\n// BAD\nsink(userInput)\n\n// GOOD\nsink(escape(userInput))\n\`\`\`\n\n## References\n\n- Common Weakness Enumeration`,
      help_uri: null,
    },
    tool: { name: s.tool ?? 'CodeQL', guid: null, version: '2.21.4' },
    most_recent_instance: instance('refs/heads/main'),
  };
});

type SecretSeed = {
  n: number;
  type: string;
  name: string;
  provider: string | null;
  validity: SecretScanningAlert['validity'];
  path: string;
  line: number;
  age: number;
  resolution?: SecretScanningAlert['resolution'];
  bypassed?: boolean;
  leaked?: boolean;
};

const SECRET_SEEDS: SecretSeed[] = [
  { n: 6, type: 'gitvault_personal_access_token', name: 'GitVault Personal Access Token', provider: 'GitVault', validity: 'active', path: 'scripts/deploy.sh', line: 14, age: 1, bypassed: true },
  { n: 5, type: 'aws_access_key_id', name: 'Amazon AWS Access Key ID', provider: 'Amazon AWS', validity: 'unknown', path: 'crates/tools/bench/config/staging.toml', line: 7, age: 3, leaked: true },
  { n: 4, type: 'slack_incoming_webhook_url', name: 'Slack Incoming Webhook URL', provider: 'Slack', validity: 'inactive', path: 'docs/ops/alerts.md', line: 42, age: 9 },
  { n: 3, type: 'stripe_api_key', name: 'Stripe API Key', provider: 'Stripe', validity: 'unknown', path: 'web/src/mock/accounts-fixtures.ts', line: 210, age: 18, resolution: 'used_in_tests' },
  { n: 2, type: 'google_api_key', name: 'Google API Key', provider: 'Google', validity: 'inactive', path: 'README.md', line: 88, age: 40, resolution: 'revoked' },
];

export const SECRET_LOCATIONS: Record<number, SecretLocation[]> = {};

export const SECRET_ALERTS: SecretScanningAlert[] = SECRET_SEEDS.map((s) => {
  const loc = (path: string, line: number, sha: string): SecretLocation => ({
    type: 'commit',
    details: { path, start_line: line, end_line: line, start_column: 12, end_column: 52, blob_sha: sha.split('').reverse().join(''), commit_sha: sha },
  });
  SECRET_LOCATIONS[s.n] = [loc(s.path, s.line, '9b2e7c41d0a85f36e1c4b7a29d8f0e6c3a5b1d72'), ...(s.n === 6 ? [loc('scripts/deploy.example.sh', 3, '4c1a8e2f9b7d03c6a5e1f8b2d9c7a4e6f0b3d518')] : [])];
  const resolved = Boolean(s.resolution);
  return {
    number: s.n,
    created_at: daysAgo(s.age),
    updated_at: daysAgo(Math.max(0, s.age - 1)),
    url: `${API}/secret-scanning/alerts/${s.n}`,
    html_url: `/OWNER/REPO/security/secret-scanning/${s.n}`,
    locations_url: `${API}/secret-scanning/alerts/${s.n}/locations`,
    state: resolved ? 'resolved' : 'open',
    secret_type: s.type,
    secret_type_display_name: s.name,
    provider: s.provider,
    validity: s.validity,
    multi_repo: false,
    first_location_detected: SECRET_LOCATIONS[s.n]?.[0]?.details,
    publicly_leaked: s.leaked ?? false,
    resolution: s.resolution ?? null,
    resolved_by: resolved ? SEC_USERS.affinepoly : null,
    resolved_at: resolved ? daysAgo(s.age - 2) : null,
    resolution_comment: resolved ? 'Key rotated in the provider console.' : null,
    push_protection_bypassed: s.bypassed ?? false,
    push_protection_bypassed_by: s.bypassed ? SEC_USERS.dana : null,
    push_protection_bypassed_at: s.bypassed ? daysAgo(s.age) : null,
    assigned_to: s.n === 6 ? SEC_USERS.alice : null,
  };
});

export const ADVISORIES: RepositoryAdvisory[] = [
  {
    ghsa_id: 'GHSA-4vq8-7h2m-9xcf',
    cve_id: 'CVE-2026-41022',
    url: `${API}/security-advisories/GHSA-4vq8-7h2m-9xcf`,
    html_url: '/OWNER/REPO/security/advisories/GHSA-4vq8-7h2m-9xcf',
    summary: 'Path traversal in the git smart HTTP endpoint',
    description:
      '### Impact\n\nA crafted `info/refs` request could read files outside the repository root on servers that serve repositories from a shared parent directory.\n\n### Patches\n\nFixed in `0.4.2`. All users should upgrade.\n\n### Workarounds\n\nServe each repository root from its own directory.\n\n### Credits\n\nReported by alice-chen.',
    severity: 'high',
    author: SEC_USERS.alice,
    publisher: SEC_USERS.affinepoly,
    identifiers: [
      { type: 'GHSA', value: 'GHSA-4vq8-7h2m-9xcf' },
      { type: 'CVE', value: 'CVE-2026-41022' },
    ],
    state: 'published',
    created_at: daysAgo(30),
    updated_at: daysAgo(12),
    published_at: daysAgo(12),
    closed_at: null,
    withdrawn_at: null,
    vulnerabilities: [{ package: { ecosystem: 'rust', name: 'gitvault-git-http' }, vulnerable_version_range: '< 0.4.2', patched_versions: '0.4.2', vulnerable_functions: [] }],
    cvss: { vector_string: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:N/A:N', score: 7.5 },
    cwes: [{ cwe_id: 'CWE-22', name: "Improper Limitation of a Pathname to a Restricted Directory ('Path Traversal')" }],
    credits: [{ login: 'alice-chen', type: 'finder' }],
    credits_detailed: [{ user: SEC_USERS.alice, type: 'finder', state: 'accepted' }],
  },
  {
    ghsa_id: 'GHSA-p3m2-wq8r-5j6v',
    cve_id: null,
    url: `${API}/security-advisories/GHSA-p3m2-wq8r-5j6v`,
    html_url: '/OWNER/REPO/security/advisories/GHSA-p3m2-wq8r-5j6v',
    summary: 'Webhook secret compared with a non-constant-time check',
    description: '### Impact\n\nWebhook signatures were compared with `==`, which may leak timing information.\n\n### Patches\n\nFixed in `0.3.9`.',
    severity: 'low',
    author: SEC_USERS.dana,
    publisher: SEC_USERS.affinepoly,
    identifiers: [{ type: 'GHSA', value: 'GHSA-p3m2-wq8r-5j6v' }],
    state: 'published',
    created_at: daysAgo(70),
    updated_at: daysAgo(60),
    published_at: daysAgo(60),
    closed_at: null,
    withdrawn_at: null,
    vulnerabilities: [{ package: { ecosystem: 'rust', name: 'gitvault-webhooks' }, vulnerable_version_range: '< 0.3.9', patched_versions: '0.3.9', vulnerable_functions: ['verify_signature'] }],
    cvss: { vector_string: 'CVSS:3.1/AV:N/AC:H/PR:N/UI:N/S:U/C:L/I:N/A:N', score: 3.7 },
    cwes: [{ cwe_id: 'CWE-208', name: 'Observable Timing Discrepancy' }],
    credits: [],
  },
  {
    ghsa_id: 'GHSA-8c4f-qq2x-hv7r',
    cve_id: null,
    url: `${API}/security-advisories/GHSA-8c4f-qq2x-hv7r`,
    html_url: '/OWNER/REPO/security/advisories/GHSA-8c4f-qq2x-hv7r',
    summary: 'Token scopes not re-checked after organization policy change',
    description: '### Impact\n\nDraft: tokens created before an organization restricted scopes kept working until expiry.',
    severity: 'medium',
    author: SEC_USERS.affinepoly,
    publisher: null,
    identifiers: [{ type: 'GHSA', value: 'GHSA-8c4f-qq2x-hv7r' }],
    state: 'draft',
    created_at: daysAgo(4),
    updated_at: daysAgo(2),
    published_at: null,
    closed_at: null,
    withdrawn_at: null,
    vulnerabilities: [{ package: { ecosystem: 'rust', name: 'gitvault-auth' }, vulnerable_version_range: '<= 0.4.3', patched_versions: null, vulnerable_functions: [] }],
    cvss: null,
    cwes: [{ cwe_id: 'CWE-863', name: 'Incorrect Authorization' }],
    credits: [],
  },
];

export const SECURITY_POLICY_MD = `# Security Policy

## Supported versions

| Version | Supported |
| ------- | --------- |
| 0.4.x   | Yes       |
| 0.3.x   | Security fixes only |
| < 0.3   | No        |

## Reporting a vulnerability

Please do **not** open a public issue. Use *Report a vulnerability* on the
Security tab to send a private report, or email security@example.invalid.

We acknowledge reports within two working days and publish an advisory once a
fix is released.
`;
