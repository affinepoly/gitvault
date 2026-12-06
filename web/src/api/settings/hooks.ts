/**
 * Repository settings client: webhooks and their deliveries.
 *
 * Endpoints (crates/api/gitvault-api-webhooks, legacy app/api/hooks.rb; not mounted yet):
 *   GET/POST          /repos/{o}/{r}/hooks
 *   GET/PATCH/DELETE  /repos/{o}/{r}/hooks/{id}
 *   PATCH             /repos/{o}/{r}/hooks/{id}/config          (merges url, content_type, secret, insecure_ssl)
 *   POST              /repos/{o}/{r}/hooks/{id}/pings, /tests
 *   GET               /repos/{o}/{r}/hooks/{id}/deliveries, /deliveries/{delivery_id}
 *   POST              /repos/{o}/{r}/hooks/{id}/deliveries/{delivery_id}/attempts (redeliver)
 *
 * The API masks the secret as `********` (`Hook#masked_config`); the UI never shows it.
 */
import type { Client } from '../client';
import { repoBase, send } from '../http';
import type { RepoLocLike } from './repo';

const base = (r: RepoLocLike) => `${repoBase(r.owner, r.repo)}/hooks`;

export interface HookConfig {
  url?: string;
  content_type?: 'json' | 'form' | string;
  /** `********` when a secret is set; absent otherwise. */
  secret?: string;
  insecure_ssl?: '0' | '1' | string;
}

/** `last_response.status`: `Hookshot::Delivery.status_code_to_label`. */
export type HookStatusLabel = 'unused' | 'active' | 'missing' | 'misconfigured' | 'hookshot_error' | 'connection_error' | 'external_service_offline' | 'timeout';

export interface Hook {
  type: string;
  id: number;
  name: string;
  active: boolean;
  events: string[];
  config: HookConfig;
  updated_at: string;
  created_at: string;
  url?: string;
  ping_url?: string;
  deliveries_url?: string;
  last_response?: { code: number | null; status: HookStatusLabel | null; message: string | null };
}

export interface HookWrite {
  name?: 'web';
  active?: boolean;
  events?: string[];
  config?: HookConfig;
}

export interface HookDeliveryItem {
  id: number;
  guid: string;
  delivered_at: string;
  redelivery: boolean;
  duration: number;
  status: string;
  status_code: number;
  event: string;
  action: string | null;
  installation_id: number | null;
  repository_id: number | null;
  throttled_at?: string | null;
}

export interface HookDelivery extends HookDeliveryItem {
  url: string;
  request: { headers: Record<string, string>; payload: unknown };
  response: { headers: Record<string, string>; payload: string | null };
}

export const hooks = (api: Client, r: RepoLocLike) => api.get<Hook[]>(`${base(r)}?per_page=100`);
export const hook = (api: Client, r: RepoLocLike, id: number | string) => api.get<Hook>(`${base(r)}/${encodeURIComponent(String(id))}`);
export const createHook = (api: Client, r: RepoLocLike, body: HookWrite) => send<Hook>(api, 'POST', base(r), { name: 'web', ...body });
/** Events and active flag; config goes through `updateHookConfig` so an unchanged secret is kept. */
export const updateHook = (api: Client, r: RepoLocLike, id: number, body: Omit<HookWrite, 'config' | 'name'>) => send<Hook>(api, 'PATCH', `${base(r)}/${id}`, body);
export const updateHookConfig = (api: Client, r: RepoLocLike, id: number, config: HookConfig) => send<HookConfig>(api, 'PATCH', `${base(r)}/${id}/config`, config);
export const deleteHook = (api: Client, r: RepoLocLike, id: number) => send(api, 'DELETE', `${base(r)}/${id}`);
export const pingHook = (api: Client, r: RepoLocLike, id: number) => send(api, 'POST', `${base(r)}/${id}/pings`);
export const hookDeliveries = (api: Client, r: RepoLocLike, id: number | string) => api.get<HookDeliveryItem[]>(`${base(r)}/${encodeURIComponent(String(id))}/deliveries?per_page=30`);
export const hookDelivery = (api: Client, r: RepoLocLike, id: number | string, deliveryId: number) =>
  api.get<HookDelivery>(`${base(r)}/${encodeURIComponent(String(id))}/deliveries/${deliveryId}`);
export const redeliver = (api: Client, r: RepoLocLike, id: number | string, deliveryId: number) =>
  send(api, 'POST', `${base(r)}/${encodeURIComponent(String(id))}/deliveries/${deliveryId}/attempts`);
