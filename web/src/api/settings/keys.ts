/**
 * Repository settings client: deploy keys and autolink references.
 *
 * Endpoints (crates/api/gitvault-api-repo-admin, legacy app/api/repository_keys.rb and
 * repository_autolinks.rb; not mounted yet):
 *   GET/POST    /repos/{o}/{r}/keys          {title, key, read_only}
 *   GET/DELETE  /repos/{o}/{r}/keys/{id}
 *   GET/POST    /repos/{o}/{r}/autolinks     {key_prefix, url_template, is_alphanumeric}
 *   GET/DELETE  /repos/{o}/{r}/autolinks/{id}
 */
import type { Client } from '../client';
import { repoBase, send } from '../http';
import type { RepoLocLike } from './repo';

export interface DeployKey {
  id: number;
  key: string;
  url?: string;
  title: string;
  verified: boolean;
  created_at: string;
  read_only: boolean;
  added_by?: string | null;
  last_used?: string | null;
  enabled?: boolean;
}

export interface Autolink {
  id: number;
  key_prefix: string;
  url_template: string;
  is_alphanumeric: boolean;
}

const keysBase = (r: RepoLocLike) => `${repoBase(r.owner, r.repo)}/keys`;
const autolinksBase = (r: RepoLocLike) => `${repoBase(r.owner, r.repo)}/autolinks`;

export const deployKeys = (api: Client, r: RepoLocLike) => api.get<DeployKey[]>(`${keysBase(r)}?per_page=100`);
export const createDeployKey = (api: Client, r: RepoLocLike, body: { title: string; key: string; read_only: boolean }) => send<DeployKey>(api, 'POST', keysBase(r), body);
export const deleteDeployKey = (api: Client, r: RepoLocLike, id: number) => send(api, 'DELETE', `${keysBase(r)}/${id}`);

export const autolinks = (api: Client, r: RepoLocLike) => api.get<Autolink[]>(autolinksBase(r));
export const createAutolink = (api: Client, r: RepoLocLike, body: Omit<Autolink, 'id'>) => send<Autolink>(api, 'POST', autolinksBase(r), body);
export const deleteAutolink = (api: Client, r: RepoLocLike, id: number) => send(api, 'DELETE', `${autolinksBase(r)}/${id}`);
