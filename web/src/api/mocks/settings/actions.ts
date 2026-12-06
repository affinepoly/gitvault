/**
 * Mock routes for Actions secrets and variables, environments, deployment branch policies and
 * environment secrets/variables (VITE_GITVAULT_MOCK=1), with in-memory state per repository.
 *
 * The public key is a real X25519 key; PUT secret opens the sealed box with the matching secret
 * key and answers 422 when it does not verify, so the browser encryption path is exercised.
 * Decrypted values are dropped immediately: like the real API, nothing ever returns them.
 */
import type { MockRoute } from '../../../mock';
import { scalarMultBase } from '../../../legacy/encryption/nacl';
import { sealOpen } from '../../../legacy/encryption/tweetsodium';
import { decode, encode } from '../../../legacy/encryption/utils';
import type { ActionsSecret, ActionsVariable, BranchPolicy, Environment, EnvironmentUpdate, ProtectionRule } from '../../settings/actions';
import { bodyOf, isoAgo, json, key, notFound, re } from './repo';

const SECRET_KEY = new Uint8Array(32).map((_, i) => (i * 37 + 11) & 0xff);
const PUBLIC_KEY = { key_id: '3380204578043523366', key: encode(scalarMultBase(SECRET_KEY)) };

interface Scope {
  secrets: ActionsSecret[];
  variables: ActionsVariable[];
}

interface EnvState {
  env: Environment;
  scope: Scope;
  policies: BranchPolicy[];
}

const repoScopes = new Map<string, Scope>();
const envs = new Map<string, EnvState[]>();
let nextId = 500;

const secret = (name: string, minutes: number): ActionsSecret => ({ name, created_at: isoAgo(minutes + 600), updated_at: isoAgo(minutes) });
const variable = (name: string, value: string, minutes: number): ActionsVariable => ({ name, value, created_at: isoAgo(minutes + 600), updated_at: isoAgo(minutes) });

function repoScope(k: string): Scope {
  let s = repoScopes.get(k);
  if (!s) {
    s = {
      secrets: [secret('DEPLOY_TOKEN', 60 * 24 * 3), secret('NPM_TOKEN', 60 * 24 * 40), secret('SLACK_WEBHOOK_URL', 90)],
      variables: [variable('NODE_VERSION', '22', 60 * 24 * 8), variable('REGISTRY_HOST', 'registry.example.com', 60 * 5)],
    };
    repoScopes.set(k, s);
  }
  return s;
}

const user = (login: string, id: number) => ({ login, id, avatar_url: '', html_url: `http://127.0.0.1:8080/${login}`, type: 'User' });

function makeEnv(name: string, rules: ProtectionRule[], policy: Environment['deployment_branch_policy'], minutes: number): Environment {
  return { id: nextId++, name, created_at: isoAgo(minutes + 6000), updated_at: isoAgo(minutes), can_admins_bypass: true, protection_rules: rules, deployment_branch_policy: policy };
}

function envsOf(k: string): EnvState[] {
  let list = envs.get(k);
  if (!list) {
    list = [
      {
        env: makeEnv(
          'production',
          [
            { id: 1, type: 'required_reviewers', prevent_self_review: true, reviewers: [{ type: 'User', reviewer: user('alice', 2) }, { type: 'User', reviewer: user('bob', 3) }] },
            { id: 2, type: 'wait_timer', wait_timer: 30 },
            { id: 3, type: 'branch_policy' },
          ],
          { protected_branches: false, custom_branch_policies: true },
          60 * 24,
        ),
        scope: { secrets: [secret('PROD_DATABASE_URL', 60 * 24 * 2), secret('AWS_SECRET_ACCESS_KEY', 60 * 24 * 12)], variables: [variable('DEPLOY_REGION', 'eu-west-1', 60 * 30)] },
        policies: [
          { id: 41, name: 'main', type: 'branch' },
          { id: 42, name: 'release/*', type: 'branch' },
          { id: 43, name: 'v*', type: 'tag' },
        ],
      },
      { env: makeEnv('staging', [{ id: 4, type: 'branch_policy' }], { protected_branches: true, custom_branch_policies: false }, 60 * 5), scope: { secrets: [secret('STAGING_TOKEN', 60 * 50)], variables: [] }, policies: [] },
      { env: makeEnv('github-pages', [], null, 60 * 24 * 30), scope: { secrets: [], variables: [] }, policies: [] },
    ];
    envs.set(k, list);
  }
  return list;
}

const findEnv = (m: RegExpMatchArray, i = 3) => envsOf(key(m)).find((e) => e.env.name === decodeURIComponent(m[i] ?? ''));

const envBody = (e: EnvState): Environment => ({ ...e.env, protection_rules: (e.env.protection_rules ?? []).filter((r) => r.type !== 'branch_policy' || e.env.deployment_branch_policy) });

const now = () => isoAgo(0);

/** Routes for one credentials scope (`/actions` or `/environments/{env}`); `scope` resolves it. */
function credentialRoutes(prefix: string, scope: (m: RegExpMatchArray) => Scope | undefined, nameIdx: number): MockRoute[] {
  return [
    { method: 'GET', path: re(`${prefix}/secrets/public-key`), handler: (m) => (scope(m) ? json(PUBLIC_KEY) : notFound()) },
    {
      method: 'GET',
      path: re(`${prefix}/secrets`),
      handler: (m) => {
        const s = scope(m);
        return s ? json({ total_count: s.secrets.length, secrets: s.secrets }) : notFound();
      },
    },
    {
      method: 'PUT',
      path: re(`${prefix}/secrets/([^/]+)`),
      handler: (m, _u, init) => {
        const s = scope(m);
        if (!s) return notFound();
        const b = bodyOf<{ encrypted_value?: string; key_id?: string }>(init);
        if (!b.encrypted_value || b.key_id !== PUBLIC_KEY.key_id) return json({ message: 'Invalid request.\n\n"key_id" is not the current key.', status: '422' }, 422);
        let opened: Uint8Array | null = null;
        try {
          opened = sealOpen(decode(b.encrypted_value), SECRET_KEY);
        } catch {
          opened = null;
        }
        if (!opened) return json({ message: 'Bad request - encrypted_value is not a valid sealed box', status: '422' }, 422);
        opened.fill(0);
        const name = decodeURIComponent(m[nameIdx] ?? '').toUpperCase();
        const existing = s.secrets.find((x) => x.name === name);
        if (existing) {
          existing.updated_at = now();
          return { status: 204 };
        }
        s.secrets.push({ name, created_at: now(), updated_at: now() });
        return { status: 201 };
      },
    },
    {
      method: 'DELETE',
      path: re(`${prefix}/secrets/([^/]+)`),
      handler: (m) => {
        const s = scope(m);
        const i = s?.secrets.findIndex((x) => x.name === decodeURIComponent(m[nameIdx] ?? '')) ?? -1;
        if (!s || i < 0) return notFound();
        s.secrets.splice(i, 1);
        return { status: 204 };
      },
    },
    {
      method: 'GET',
      path: re(`${prefix}/variables`),
      handler: (m) => {
        const s = scope(m);
        return s ? json({ total_count: s.variables.length, variables: s.variables }) : notFound();
      },
    },
    {
      method: 'POST',
      path: re(`${prefix}/variables`),
      handler: (m, _u, init) => {
        const s = scope(m);
        if (!s) return notFound();
        const b = bodyOf<{ name?: string; value?: string }>(init);
        const name = (b.name ?? '').toUpperCase();
        if (!name || b.value === undefined) return json({ message: 'Invalid request.\n\n"name" and "value" are required.', status: '422' }, 422);
        if (s.variables.some((v) => v.name === name)) return json({ message: 'Already exists - Variable already exists', status: '409' }, 409);
        s.variables.push({ name, value: b.value, created_at: now(), updated_at: now() });
        return { status: 201, body: {} };
      },
    },
    {
      method: 'GET',
      path: re(`${prefix}/variables/([^/]+)`),
      handler: (m) => {
        const v = scope(m)?.variables.find((x) => x.name === decodeURIComponent(m[nameIdx] ?? ''));
        return v ? json(v) : notFound();
      },
    },
    {
      method: 'GET',
      path: re(`${prefix}/secrets/([^/]+)`),
      handler: (m) => {
        const v = scope(m)?.secrets.find((x) => x.name === decodeURIComponent(m[nameIdx] ?? ''));
        return v ? json(v) : notFound();
      },
    },
    {
      method: 'PATCH',
      path: re(`${prefix}/variables/([^/]+)`),
      handler: (m, _u, init) => {
        const s = scope(m);
        const v = s?.variables.find((x) => x.name === decodeURIComponent(m[nameIdx] ?? ''));
        if (!v) return notFound();
        const b = bodyOf<{ name?: string; value?: string }>(init);
        if (b.name) v.name = b.name.toUpperCase();
        if (b.value !== undefined) v.value = b.value;
        v.updated_at = now();
        return { status: 204 };
      },
    },
    {
      method: 'DELETE',
      path: re(`${prefix}/variables/([^/]+)`),
      handler: (m) => {
        const s = scope(m);
        const i = s?.variables.findIndex((x) => x.name === decodeURIComponent(m[nameIdx] ?? '')) ?? -1;
        if (!s || i < 0) return notFound();
        s.variables.splice(i, 1);
        return { status: 204 };
      },
    },
  ];
}

function applyUpdate(e: EnvState, b: EnvironmentUpdate): void {
  const rules: ProtectionRule[] = (e.env.protection_rules ?? []).filter((r) => r.type === 'branch_policy');
  const old = e.env.protection_rules ?? [];
  const reviewers = b.reviewers === undefined ? (old.find((r) => r.type === 'required_reviewers') as Extract<ProtectionRule, { type: 'required_reviewers' }> | undefined)?.reviewers : null;
  const wait = b.wait_timer ?? (old.find((r) => r.type === 'wait_timer') as Extract<ProtectionRule, { type: 'wait_timer' }> | undefined)?.wait_timer ?? 0;
  const known = [user('alice', 2), user('bob', 3), user('carol', 4), user('dave', 5), user('affinepoly', 1)];
  const revs = b.reviewers ? b.reviewers.map((r) => ({ type: r.type, reviewer: known.find((u) => u.id === r.id) ?? user(`user${r.id}`, r.id) })) : reviewers;
  if (revs && revs.length) rules.unshift({ id: nextId++, type: 'required_reviewers', prevent_self_review: b.prevent_self_review ?? false, reviewers: revs });
  if (wait > 0) rules.push({ id: nextId++, type: 'wait_timer', wait_timer: wait });
  if (b.deployment_branch_policy !== undefined) {
    e.env.deployment_branch_policy = b.deployment_branch_policy;
    if (b.deployment_branch_policy && !rules.some((r) => r.type === 'branch_policy')) rules.push({ id: nextId++, type: 'branch_policy' });
  }
  if (b.can_admins_bypass !== undefined) e.env.can_admins_bypass = b.can_admins_bypass;
  e.env.protection_rules = rules;
  e.env.updated_at = now();
}

const ENV = '/environments/([^/]+)';

export const actionsMockRoutes: MockRoute[] = [
  ...credentialRoutes('/actions', (m) => repoScope(key(m)), 3),
  ...credentialRoutes(ENV, (m) => findEnv(m)?.scope, 4),
  {
    method: 'GET',
    path: re('/environments'),
    handler: (m) => {
      const list = envsOf(key(m));
      return json({ total_count: list.length, environments: list.map(envBody) });
    },
  },
  {
    method: 'GET',
    path: re(ENV),
    handler: (m) => {
      const e = findEnv(m);
      return e ? json(envBody(e)) : notFound();
    },
  },
  {
    method: 'PUT',
    path: re(ENV),
    handler: (m, _u, init) => {
      const name = decodeURIComponent(m[3] ?? '');
      if (!name || name.length > 255 || /[,]/.test(name)) return json({ message: 'Validation Failed', errors: [{ field: 'name', code: 'invalid' }], status: '422' }, 422);
      const list = envsOf(key(m));
      let e = list.find((x) => x.env.name === name);
      if (!e) {
        e = { env: makeEnv(name, [], null, 0), scope: { secrets: [], variables: [] }, policies: [] };
        list.push(e);
      }
      applyUpdate(e, bodyOf<EnvironmentUpdate>(init));
      return json(envBody(e));
    },
  },
  {
    method: 'DELETE',
    path: re(ENV),
    handler: (m) => {
      const list = envsOf(key(m));
      const i = list.findIndex((x) => x.env.name === decodeURIComponent(m[3] ?? ''));
      if (i < 0) return notFound();
      list.splice(i, 1);
      return { status: 204 };
    },
  },
  {
    method: 'GET',
    path: re(`${ENV}/deployment-branch-policies`),
    handler: (m) => {
      const e = findEnv(m);
      return e ? json({ total_count: e.policies.length, branch_policies: e.policies }) : notFound();
    },
  },
  {
    method: 'POST',
    path: re(`${ENV}/deployment-branch-policies`),
    handler: (m, _u, init) => {
      const e = findEnv(m);
      if (!e) return notFound();
      if (!e.env.deployment_branch_policy?.custom_branch_policies) return json({ message: 'Custom branch policies are not enabled for this environment', status: '404' }, 404);
      const b = bodyOf<{ name?: string; type?: 'branch' | 'tag' }>(init);
      if (!b.name) return json({ message: 'Validation Failed', status: '422' }, 422);
      const p: BranchPolicy = { id: nextId++, name: b.name, type: b.type ?? 'branch' };
      e.policies.push(p);
      return json(p);
    },
  },
  {
    method: 'PUT',
    path: re(String.raw`${ENV}/deployment-branch-policies/(\d+)`),
    handler: (m, _u, init) => {
      const p = findEnv(m)?.policies.find((x) => x.id === Number(m[4]));
      if (!p) return notFound();
      p.name = bodyOf<{ name?: string }>(init).name ?? p.name;
      return json(p);
    },
  },
  {
    method: 'DELETE',
    path: re(String.raw`${ENV}/deployment-branch-policies/(\d+)`),
    handler: (m) => {
      const e = findEnv(m);
      const i = e?.policies.findIndex((x) => x.id === Number(m[4])) ?? -1;
      if (!e || i < 0) return notFound();
      e.policies.splice(i, 1);
      return { status: 204 };
    },
  },
];
