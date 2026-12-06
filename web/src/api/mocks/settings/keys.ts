/**
 * Mock routes for deploy keys and autolink references (VITE_GITVAULT_MOCK=1), in memory per
 * repository. Shapes follow crates/api/gitvault-api-repo-admin/src/serial.rs
 * (`deploy_key_hash`, `autolink_hash`).
 */
import type { MockRoute } from '../../../mock';
import type { Autolink, DeployKey } from '../../settings/keys';
import { bodyOf, isoAgo, json, key, notFound, re } from './repo';

const keys = new Map<string, DeployKey[]>();
const links = new Map<string, Autolink[]>();
let nextKey = 500;
let nextLink = 40;

const failed = (resource: string, field: string, message: string) => json({ message: 'Validation Failed', errors: [{ resource, field, code: 'custom', message }], status: '422' }, 422);

function keysOf(m: RegExpMatchArray): DeployKey[] {
  const k = key(m);
  let list = keys.get(k);
  if (!list) {
    list = [
      { id: 401, title: 'ci-deploy', key: 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIC/RGOBHtDUiZWUbqchjFvEkL6umfTvTDrL/1/OHV1rD', verified: true, read_only: true, created_at: isoAgo(60 * 24 * 120), last_used: isoAgo(60 * 3), added_by: 'affinepoly', enabled: true },
      { id: 402, title: 'release bot (write)', key: 'ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQDKbVQGcdvbC2O1Hlz6zXnMWs1rU3h8GZ0n1tXkY2Nq', verified: true, read_only: false, created_at: isoAgo(60 * 24 * 30), last_used: null, added_by: 'bob', enabled: true },
    ];
    keys.set(k, list);
  }
  return list;
}

function linksOf(m: RegExpMatchArray): Autolink[] {
  const k = key(m);
  let list = links.get(k);
  if (!list) {
    list = [
      { id: 31, key_prefix: 'JIRA-', url_template: 'https://jira.example.com/browse/JIRA-<num>', is_alphanumeric: false },
      { id: 32, key_prefix: 'TICKET-', url_template: 'https://tickets.example.com/view?id=<num>', is_alphanumeric: true },
    ];
    links.set(k, list);
  }
  return list;
}

export const keysMockRoutes: MockRoute[] = [
  { method: 'GET', path: re('/keys'), handler: (m) => json(keysOf(m)) },
  {
    method: 'POST',
    path: re('/keys'),
    handler: (m, _u, init) => {
      const b = bodyOf<{ title?: string; key?: string; read_only?: boolean }>(init);
      if (!b.key || !/^(ssh-|ecdsa-|sk-)\S+ [A-Za-z0-9+/=]+/.test(b.key.trim())) return failed('PublicKey', 'key', 'key is invalid. You must supply a key in OpenSSH public key format');
      const list = keysOf(m);
      if (list.some((x) => x.key.split(' ')[1] === b.key?.trim().split(/\s+/)[1])) return failed('PublicKey', 'key', 'key is already in use');
      const dk: DeployKey = { id: nextKey++, title: b.title || 'deploy key', key: b.key.trim().split(/\s+/).slice(0, 2).join(' '), verified: true, read_only: b.read_only ?? true, created_at: isoAgo(0), last_used: null, added_by: 'affinepoly', enabled: true };
      list.push(dk);
      return json(dk, 201);
    },
  },
  { method: 'GET', path: re(String.raw`/keys/(\d+)`), handler: (m) => json(keysOf(m).find((x) => x.id === Number(m[3])) ?? null, keysOf(m).some((x) => x.id === Number(m[3])) ? 200 : 404) },
  {
    method: 'DELETE',
    path: re(String.raw`/keys/(\d+)`),
    handler: (m) => {
      const list = keysOf(m);
      const i = list.findIndex((x) => x.id === Number(m[3]));
      if (i < 0) return notFound();
      list.splice(i, 1);
      return { status: 204 };
    },
  },
  { method: 'GET', path: re('/autolinks'), handler: (m) => json(linksOf(m)) },
  {
    method: 'POST',
    path: re('/autolinks'),
    handler: (m, _u, init) => {
      const b = bodyOf<Partial<Autolink>>(init);
      const list = linksOf(m);
      if (!b.key_prefix) return failed('KeyLink', 'key_prefix', "key_prefix can't be blank");
      if (list.some((x) => x.key_prefix.toLowerCase() === b.key_prefix?.toLowerCase())) return failed('KeyLink', 'key_prefix', 'key_prefix has already been taken');
      if (!b.url_template?.includes('<num>')) return failed('KeyLink', 'url_template', 'url_template is missing a <num> token');
      const l: Autolink = { id: nextLink++, key_prefix: b.key_prefix, url_template: b.url_template, is_alphanumeric: b.is_alphanumeric ?? true };
      list.push(l);
      return json(l, 201);
    },
  },
  {
    method: 'DELETE',
    path: re(String.raw`/autolinks/(\d+)`),
    handler: (m) => {
      const list = linksOf(m);
      const i = list.findIndex((x) => x.id === Number(m[3]));
      if (i < 0) return notFound();
      list.splice(i, 1);
      return { status: 204 };
    },
  },
];
