/**
 * Repository settings client: GitVault Pages (crates/api/gitvault-api-pages, legacy
 * app/api/repository_pages.rb).
 *   GET/POST/PUT/DELETE /repos/{o}/{r}/pages
 *   GET /repos/{o}/{r}/pages/builds/latest
 *   POST /repos/{o}/{r}/pages/builds
 * GET /pages returns 404 when the repository has no site, so callers treat 404 as "no site";
 * a server that does not serve Pages at all answers every one of these with 404 too, which is
 * why the page first checks the latest-build endpoint shape (see PagesPage).
 */
import type { Client } from '../client';
import { repoBase, send } from '../http';

export interface RepoLocLike {
  owner: string;
  repo: string;
}

export type PagesBuildType = 'legacy' | 'workflow';

export interface PagesSite {
  url?: string;
  status: 'built' | 'building' | 'errored' | null;
  cname: string | null;
  custom_404?: boolean;
  html_url?: string;
  build_type?: PagesBuildType | null;
  source?: { branch: string; path: '/' | '/docs' };
  public?: boolean;
  https_enforced?: boolean;
  https_certificate?: { state: string; description?: string; domains?: string[]; expires_at?: string };
}

export interface PagesBuild {
  url?: string;
  status: string;
  error?: { message: string | null };
  pusher?: { login: string } | null;
  commit?: string;
  duration?: number;
  created_at: string;
  updated_at: string;
}

export type PagesUpdate = Partial<{
  cname: string | null;
  https_enforced: boolean;
  build_type: PagesBuildType;
  source: { branch: string; path: '/' | '/docs' };
  public: boolean;
}>;

const base = (r: RepoLocLike) => `${repoBase(r.owner, r.repo)}/pages`;

export const pagesSite = (api: Client, r: RepoLocLike) => api.get<PagesSite>(base(r));
export const latestPagesBuild = (api: Client, r: RepoLocLike) => api.get<PagesBuild>(`${base(r)}/builds/latest`);
export const createPagesSite = (api: Client, r: RepoLocLike, body: { build_type: PagesBuildType; source?: { branch: string; path: '/' | '/docs' } }) =>
  send<PagesSite>(api, 'POST', base(r), body);
export const updatePagesSite = (api: Client, r: RepoLocLike, body: PagesUpdate) => send(api, 'PUT', base(r), body);
export const deletePagesSite = (api: Client, r: RepoLocLike) => send(api, 'DELETE', base(r));
export const requestPagesBuild = (api: Client, r: RepoLocLike) => send(api, 'POST', `${base(r)}/builds`);
