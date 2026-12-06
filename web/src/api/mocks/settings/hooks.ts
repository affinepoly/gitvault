/**
 * Mock routes for the webhook endpoints (VITE_GITVAULT_MOCK=1), with in-memory hooks and
 * deliveries per repository. Shapes follow crates/api/gitvault-api-webhooks/src/serial.rs
 * (`repo_hook_hash`, `delivery_item`, `delivery_full`); the secret is masked as `********`.
 */
import type { MockRoute } from '../../../mock';
import type { Hook, HookConfig, HookDelivery, HookWrite } from '../../settings/hooks';
import { bodyOf, isoAgo, json, key, notFound, re } from './repo';

interface StoredHook {
  hook: Hook;
  secret: string | null;
  deliveries: HookDelivery[];
}

const store = new Map<string, StoredHook[]>();
let nextHook = 300;
let nextDelivery = 9000;

const guid = (n: number) => `${n.toString(16).padStart(8, '0')}-a1b2-11ef-8c3d-${(n * 7919).toString(16).padStart(12, '0')}`;

function delivery(event: string, action: string | null, code: number, minutesAgo: number, url: string, redelivery = false): HookDelivery {
  const id = nextDelivery++;
  const payload = { action: action ?? undefined, repository: { full_name: 'affinepoly/gitvault' }, sender: { login: 'affinepoly' }, zen: event === 'ping' ? 'Keep it logically awesome.' : undefined };
  return {
    id,
    guid: guid(id),
    delivered_at: isoAgo(minutesAgo),
    redelivery,
    duration: code ? 0.21 : 10,
    status: code >= 200 && code < 300 ? 'OK' : code ? `Invalid HTTP Response: ${code}` : 'timed out',
    status_code: code,
    event,
    action,
    installation_id: null,
    repository_id: 4242,
    url,
    request: {
      headers: {
        Accept: '*/*',
        'Content-Type': 'application/json',
        'User-Agent': 'GitVault-Hookshot/7d1c0e5',
        'X-GitVault-Delivery': guid(id),
        'X-GitVault-Event': event,
        'X-GitVault-Hook-ID': '301',
      },
      payload,
    },
    response: code
      ? { headers: { 'Content-Type': 'text/plain; charset=utf-8', Date: new Date(Date.now() - minutesAgo * 60_000).toUTCString() }, payload: code < 300 ? 'ok' : 'Internal Server Error' }
      : { headers: {}, payload: null },
  };
}

function makeHook(id: number, url: string, events: string[], active: boolean, last: Hook['last_response'], contentType: string, secret: string | null): Hook {
  const config: HookConfig = { url, content_type: contentType, insecure_ssl: '0' };
  if (secret) config.secret = '********';
  return { type: 'Repository', id, name: 'web', active, events, config, created_at: isoAgo(60 * 24 * 40), updated_at: isoAgo(60 * 24 * 3), last_response: last };
}

function hooksOf(m: RegExpMatchArray): StoredHook[] {
  const k = key(m);
  let list = store.get(k);
  if (!list) {
    const ci = 'https://ci.example.com/gitvault/hook';
    const chat = 'https://chat.example.org/services/T000/B000/hook';
    const old = 'https://deploy.internal.example.net:8443/webhooks';
    list = [
      {
        hook: makeHook(301, ci, ['push', 'pull_request'], true, { code: 200, status: 'active', message: 'OK' }, 'json', 'shh'),
        secret: 'shh',
        deliveries: [delivery('push', null, 200, 12, ci), delivery('pull_request', 'opened', 200, 95, ci), delivery('push', null, 500, 60 * 5, ci), delivery('push', null, 200, 60 * 5 - 3, ci, true), delivery('ping', null, 200, 60 * 24 * 40, ci)],
      },
      { hook: makeHook(302, chat, ['*'], true, { code: 502, status: 'misconfigured', message: 'Invalid HTTP Response: 502' }, 'form', null), secret: null, deliveries: [delivery('issues', 'opened', 502, 30, chat)] },
      { hook: makeHook(303, old, ['push'], false, { code: null, status: 'unused', message: null }, 'json', null), secret: null, deliveries: [] },
    ];
    store.set(k, list);
  }
  return list;
}

const find = (m: RegExpMatchArray) => hooksOf(m).find((h) => h.hook.id === Number(m[3]));

function applyConfig(h: StoredHook, c: HookConfig) {
  const { secret, ...rest } = c;
  Object.assign(h.hook.config, rest);
  if (secret !== undefined) {
    h.secret = secret || null;
    if (secret) h.hook.config.secret = '********';
    else delete h.hook.config.secret;
  }
  h.hook.updated_at = isoAgo(0);
}

const invalidUrl = () => json({ message: 'Validation Failed', errors: [{ resource: 'Hook', code: 'custom', message: 'url is not a valid URL' }], status: '422' }, 422);
const validUrl = (u?: string) => !!u && /^https?:\/\/[^\s]+$/.test(u);

export const hooksMockRoutes: MockRoute[] = [
  { method: 'GET', path: re('/hooks'), handler: (m) => json(hooksOf(m).map((h) => h.hook)) },
  {
    method: 'POST',
    path: re('/hooks'),
    handler: (m, _u, init) => {
      const b = bodyOf<HookWrite>(init);
      if (!validUrl(b.config?.url)) return invalidUrl();
      const id = nextHook++;
      const secret = b.config?.secret || null;
      const h: StoredHook = { hook: makeHook(id, b.config?.url ?? '', b.events ?? ['push'], b.active ?? true, { code: 200, status: 'active', message: 'OK' }, b.config?.content_type ?? 'form', secret), secret, deliveries: [] };
      if (b.config?.insecure_ssl) h.hook.config.insecure_ssl = b.config.insecure_ssl;
      h.hook.created_at = h.hook.updated_at = isoAgo(0);
      h.deliveries.push(delivery('ping', null, 200, 0, h.hook.config.url ?? ''));
      hooksOf(m).push(h);
      return json(h.hook, 201);
    },
  },
  { method: 'GET', path: re(String.raw`/hooks/(\d+)`), handler: (m) => (find(m) ? json(find(m)?.hook) : notFound()) },
  {
    method: 'PATCH',
    path: re(String.raw`/hooks/(\d+)`),
    handler: (m, _u, init) => {
      const h = find(m);
      if (!h) return notFound();
      const b = bodyOf<HookWrite>(init);
      if (b.events) h.hook.events = b.events;
      if (b.active !== undefined) h.hook.active = b.active;
      if (b.config) applyConfig(h, b.config);
      h.hook.updated_at = isoAgo(0);
      return json(h.hook);
    },
  },
  {
    method: 'PATCH',
    path: re(String.raw`/hooks/(\d+)/config`),
    handler: (m, _u, init) => {
      const h = find(m);
      if (!h) return notFound();
      const c = bodyOf<HookConfig>(init);
      if (c.url !== undefined && !validUrl(c.url)) return invalidUrl();
      applyConfig(h, c);
      return json(h.hook.config);
    },
  },
  {
    method: 'DELETE',
    path: re(String.raw`/hooks/(\d+)`),
    handler: (m) => {
      const list = hooksOf(m);
      const i = list.findIndex((h) => h.hook.id === Number(m[3]));
      if (i < 0) return notFound();
      list.splice(i, 1);
      return { status: 204 };
    },
  },
  {
    method: 'POST',
    path: re(String.raw`/hooks/(\d+)/(pings|tests)`),
    handler: (m) => {
      const h = find(m);
      if (!h) return notFound();
      h.deliveries.unshift(delivery(m[4] === 'pings' ? 'ping' : 'push', null, 200, 0, h.hook.config.url ?? ''));
      return { status: 204 };
    },
  },
  {
    method: 'GET',
    path: re(String.raw`/hooks/(\d+)/deliveries`),
    handler: (m) => {
      const h = find(m);
      if (!h) return notFound();
      return json(h.deliveries.map(({ url: _u, request: _q, response: _r, ...item }) => ({ ...item, throttled_at: null })));
    },
  },
  {
    method: 'GET',
    path: re(String.raw`/hooks/(\d+)/deliveries/(\d+)`),
    handler: (m) => {
      const d = find(m)?.deliveries.find((x) => x.id === Number(m[4]));
      return d ? json({ ...d, throttled_at: null }) : notFound();
    },
  },
  {
    method: 'POST',
    path: re(String.raw`/hooks/(\d+)/deliveries/(\d+)/attempts`),
    handler: (m) => {
      const h = find(m);
      const d = h?.deliveries.find((x) => x.id === Number(m[4]));
      if (!h || !d) return notFound();
      const again = delivery(d.event, d.action, 200, 0, h.hook.config.url ?? '', true);
      again.request.payload = d.request.payload;
      h.deliveries.unshift(again);
      return json({}, 202);
    },
  },
];
