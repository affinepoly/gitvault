/**
 * Mock routes for Rulesets, Branches (classic branch protection) and Tags (VITE_GITVAULT_MOCK=1).
 * State lives in memory per repository: rulesets (one branch ruleset and one tag ruleset to start)
 * and per-branch protections (`main` protected). Shapes follow gitvault-api-protection
 * (ruleset.rs, views.rs). Also serves the editor's suggestion sources: `/branches` (with the
 * protected flags of this state, `?protected=true`), `/tags`, and statuses / check runs on a ref.
 */
import type { MockRoute } from '../../../mock';
import type { BranchProtection, RestRuleset } from '../../settings/rules';
import { bodyOf, isoAgo, json, key, notFound, re } from './repo';

const BRANCHES = ['main', 'develop', 'release/v1', 'feature/settings'];
const TAGS = ['v1.0.0', 'v1.1.0', 'v2.0.0-beta'];
const CHECKS = ['build', 'test (ubuntu-latest)', 'lint', 'ci/gitvault: deploy-preview'];

const rulesets = new Map<string, RestRuleset[]>();
const protections = new Map<string, Map<string, BranchProtection>>();
let nextId = 41;

const validationFailed = (errors: string[]) =>
  json({ message: 'Validation Failed', errors, documentation_url: 'https://docs.gitvault.com/rest/repos/rules', status: '422' }, 422);

function rulesetsOf(m: RegExpMatchArray): RestRuleset[] {
  const k = key(m);
  let list = rulesets.get(k);
  if (!list) {
    const repoName = k;
    list = [
      {
        id: 7,
        name: 'Protect main',
        target: 'branch',
        source_type: 'Repository',
        source: repoName,
        enforcement: 'active',
        conditions: { ref_name: { include: ['~DEFAULT_BRANCH', 'refs/heads/release/**/*'], exclude: [] } },
        rules: [
          { type: 'deletion' },
          { type: 'non_fast_forward' },
          {
            type: 'pull_request',
            parameters: {
              required_approving_review_count: 1,
              dismiss_stale_reviews_on_push: true,
              require_code_owner_review: false,
              require_last_push_approval: false,
              required_review_thread_resolution: true,
              allowed_merge_methods: ['merge', 'squash', 'rebase'],
            },
          },
          { type: 'required_status_checks', parameters: { strict_required_status_checks_policy: true, do_not_enforce_on_create: false, required_status_checks: [{ context: 'build' }, { context: 'test (ubuntu-latest)' }] } },
        ],
        bypass_actors: [{ actor_id: 5, actor_type: 'RepositoryRole', bypass_mode: 'always' }],
        created_at: isoAgo(60 * 24 * 12),
        updated_at: isoAgo(60 * 5),
      },
      {
        id: 9,
        name: 'Release tags',
        target: 'tag',
        source_type: 'Repository',
        source: repoName,
        enforcement: 'evaluate',
        conditions: { ref_name: { include: ['refs/tags/v*'], exclude: ['refs/tags/*-beta'] } },
        rules: [{ type: 'deletion' }, { type: 'update', parameters: { update_allows_fetch_and_merge: false } }],
        bypass_actors: [],
        created_at: isoAgo(60 * 24 * 3),
        updated_at: isoAgo(60 * 24 * 3),
      },
    ];
    rulesets.set(k, list);
  }
  return list;
}

function protectionsOf(m: RegExpMatchArray): Map<string, BranchProtection> {
  const k = key(m);
  let p = protections.get(k);
  if (!p) {
    p = new Map([
      [
        'main',
        {
          required_status_checks: { strict: true, contexts: ['build'], checks: [{ context: 'build', app_id: null }] },
          required_pull_request_reviews: { dismiss_stale_reviews: true, require_code_owner_reviews: false, require_last_push_approval: false, required_approving_review_count: 1 },
          required_signatures: { enabled: false },
          enforce_admins: { enabled: false },
          required_linear_history: { enabled: true },
          allow_force_pushes: { enabled: false },
          allow_deletions: { enabled: false },
          block_creations: { enabled: false },
          required_conversation_resolution: { enabled: false },
          lock_branch: { enabled: false },
          allow_fork_syncing: { enabled: false },
          restrictions: null,
        },
      ],
    ]);
    protections.set(k, p);
  }
  return p;
}

type RulesetBody = Partial<Pick<RestRuleset, 'name' | 'target' | 'enforcement' | 'conditions' | 'rules' | 'bypass_actors'>>;

function validate(b: RulesetBody, list: RestRuleset[], selfId?: number): string[] {
  const errors: string[] = [];
  if (!b.name || !b.name.trim()) errors.push('Name must not be blank');
  else if (list.some((r) => r.name === b.name && r.id !== selfId)) errors.push('Name must be unique');
  if (b.enforcement && !['active', 'evaluate', 'disabled'].includes(b.enforcement)) errors.push('Enforcement is invalid');
  for (const rule of b.rules ?? []) {
    if (rule.type === 'required_status_checks') {
      const checks = (rule.parameters?.required_status_checks as unknown[] | undefined) ?? [];
      if (checks.length === 0) errors.push('rules.required_status_checks must have at least 1 required status check');
    }
    if (rule.type === 'pull_request' && b.target === 'tag') errors.push('rules.pull_request is not supported for tag rulesets');
  }
  return errors;
}

/** The list omits conditions and rules, as the server does. */
const summary = ({ conditions: _c, rules: _r, ...rest }: RestRuleset) => rest;

const branchPath = (s: string) => re(`/branches/(.+?)${s}`);

export const rulesMockRoutes: MockRoute[] = [
  { method: 'GET', path: re('/rulesets'), handler: (m) => json(rulesetsOf(m).map(summary)) },
  {
    method: 'POST',
    path: re('/rulesets'),
    handler: (m, _u, init) => {
      const list = rulesetsOf(m);
      const b = bodyOf<RulesetBody>(init);
      const errors = validate(b, list);
      if (errors.length) return validationFailed(errors);
      const r: RestRuleset = {
        id: nextId++,
        name: (b.name ?? '').trim(),
        target: b.target ?? 'branch',
        source_type: 'Repository',
        source: key(m),
        enforcement: b.enforcement ?? 'disabled',
        conditions: b.conditions ?? { ref_name: { include: [], exclude: [] } },
        rules: b.rules ?? [],
        bypass_actors: b.bypass_actors ?? [],
        created_at: isoAgo(0),
        updated_at: isoAgo(0),
      };
      list.push(r);
      return json(r, 201);
    },
  },
  {
    method: 'GET',
    path: re(String.raw`/rulesets/(\d+)`),
    handler: (m) => {
      const r = rulesetsOf(m).find((x) => x.id === Number(m[3]));
      return r ? json(r) : notFound();
    },
  },
  {
    method: 'PUT',
    path: re(String.raw`/rulesets/(\d+)`),
    handler: (m, _u, init) => {
      const list = rulesetsOf(m);
      const r = list.find((x) => x.id === Number(m[3]));
      if (!r) return notFound();
      const b = bodyOf<RulesetBody>(init);
      const errors = validate({ ...r, ...b }, list, r.id);
      if (errors.length) return validationFailed(errors);
      Object.assign(r, b, { name: (b.name ?? r.name).trim(), updated_at: isoAgo(0) });
      return json(r);
    },
  },
  {
    method: 'DELETE',
    path: re(String.raw`/rulesets/(\d+)`),
    handler: (m) => {
      const list = rulesetsOf(m);
      const i = list.findIndex((x) => x.id === Number(m[3]));
      if (i < 0) return notFound();
      list.splice(i, 1);
      return { status: 204 };
    },
  },
  {
    method: 'GET',
    path: re('/branches'),
    handler: (m, url) => {
      const p = protectionsOf(m);
      const all = BRANCHES.map((name) => ({ name, protected: p.has(name), commit: { sha: '0'.repeat(40), url: '' } }));
      // Classic rules are keyed by pattern; a pattern need not name an existing branch.
      if (url.searchParams.get('protected') === 'true') return json([...p.keys()].map((name) => ({ name, protected: true, commit: { sha: '0'.repeat(40), url: '' } })));
      return json(all);
    },
  },
  { method: 'GET', path: re('/tags'), handler: () => json(TAGS.map((name) => ({ name, commit: { sha: '0'.repeat(40), url: '' } }))) },
  {
    method: 'GET',
    path: re('/commits/([^/]+)/status'),
    handler: () => json({ state: 'success', statuses: CHECKS.slice(3).map((context) => ({ context, state: 'success' })), total_count: 1 }),
  },
  {
    method: 'GET',
    path: re('/commits/([^/]+)/check-runs'),
    handler: () => json({ total_count: 3, check_runs: CHECKS.slice(0, 3).map((name, i) => ({ id: i + 1, name, status: 'completed', conclusion: 'success' })) }),
  },
  {
    method: 'POST',
    path: branchPath('/protection/required_signatures'),
    handler: (m) => {
      const p = protectionsOf(m).get(decodeURIComponent(m[3] ?? ''));
      if (!p) return notFound();
      p.required_signatures = { enabled: true };
      return json({ enabled: true });
    },
  },
  {
    method: 'DELETE',
    path: branchPath('/protection/required_signatures'),
    handler: (m) => {
      const p = protectionsOf(m).get(decodeURIComponent(m[3] ?? ''));
      if (!p) return notFound();
      p.required_signatures = { enabled: false };
      return { status: 204 };
    },
  },
  {
    method: 'GET',
    path: branchPath('/protection'),
    handler: (m) => {
      const p = protectionsOf(m).get(decodeURIComponent(m[3] ?? ''));
      return p ? json(p) : json({ message: 'Branch not protected', status: '404' }, 404);
    },
  },
  {
    method: 'PUT',
    path: branchPath('/protection'),
    handler: (m, _u, init) => {
      const name = decodeURIComponent(m[3] ?? '');
      const b = bodyOf<Record<string, unknown>>(init);
      const missing = ['required_status_checks', 'enforce_admins', 'required_pull_request_reviews', 'restrictions'].filter((k) => !(k in b));
      if (missing.length) return validationFailed(missing.map((k) => `${k} is missing`));
      const map = protectionsOf(m);
      const prev = map.get(name);
      const sc = b.required_status_checks as { strict: boolean; checks?: { context: string }[]; contexts?: string[] } | null;
      const contexts = sc ? [...(sc.contexts ?? []), ...(sc.checks ?? []).map((c) => c.context)] : [];
      const en = (k: string) => ({ enabled: !!b[k] });
      const p: BranchProtection = {
        required_status_checks: sc ? { strict: !!sc.strict, contexts, checks: contexts.map((context) => ({ context, app_id: null })) } : null,
        required_pull_request_reviews: (b.required_pull_request_reviews as BranchProtection['required_pull_request_reviews']) ?? null,
        required_signatures: prev?.required_signatures ?? { enabled: false },
        enforce_admins: en('enforce_admins'),
        required_linear_history: en('required_linear_history'),
        allow_force_pushes: en('allow_force_pushes'),
        allow_deletions: en('allow_deletions'),
        block_creations: en('block_creations'),
        required_conversation_resolution: en('required_conversation_resolution'),
        lock_branch: en('lock_branch'),
        allow_fork_syncing: en('allow_fork_syncing'),
        restrictions: null,
      };
      map.set(name, p);
      return json(p);
    },
  },
  {
    method: 'DELETE',
    path: branchPath('/protection'),
    handler: (m) => {
      const map = protectionsOf(m);
      if (!map.delete(decodeURIComponent(m[3] ?? ''))) return notFound();
      return { status: 204 };
    },
  },
];
