/**
 * Web sign-in endpoints (crates/api/gitvault-web-signin): the browser session, two-factor
 * authentication, sudo mode, password reset and the session settings. They live on the web paths
 * (`/session`, `/sessions/two-factor`, `/password_reset/...`) under the client base, answer JSON,
 * and authenticate with the session cookie; every write carries the session's CSRF token as
 * `Scoped-CSRF-Token`. A `csrf_token` in any answer replaces the client's (sign-in, sudo and
 * two-factor changes re-key the session).
 *
 * Unlike the REST calls, a 401 here never triggers the client's `onUnauthorized` redirect: these
 * pages show the error themselves.
 */
import { apiUrl, type Client } from './client';
import type { User } from './types';

/** A failed sign-in call: the server's `error` text and its flags. */
export class SignInError extends Error {
  readonly status: number;
  /** 403 `sudo_required`: confirm access, then retry. */
  readonly sudoRequired: boolean;
  /** 401 `sign_in_required`: the session is gone. */
  readonly signInRequired: boolean;
  /** The half-finished sign-in expired: start again at /login. */
  readonly restart: boolean;
  /** A password reset needs its second factor first. */
  readonly twoFactorRequired: boolean;
  /** Validation messages (password rules). */
  readonly errors: string[];

  constructor(status: number, body: Record<string, unknown> | null) {
    const msg = typeof body?.error === 'string' && body.error ? body.error : status === 0 ? 'Network error' : `HTTP ${status}`;
    super(msg);
    this.name = 'SignInError';
    this.status = status;
    this.sudoRequired = body?.sudo_required === true;
    this.signInRequired = body?.sign_in_required === true;
    this.restart = body?.restart === true;
    this.twoFactorRequired = body?.two_factor_required === true;
    this.errors = Array.isArray(body?.errors) ? body.errors.filter((e): e is string => typeof e === 'string') : [];
  }
}

/** One web sign-in request; updates `client.csrf` from the answer. */
export async function web<T>(client: Client, method: string, path: string, body?: Record<string, string>): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json' };
  const csrf = client.getCsrf();
  if (method !== 'GET' && csrf) headers['Scoped-CSRF-Token'] = csrf;
  const init: Parameters<Client['fetchImpl']>[1] = { headers, credentials: 'same-origin', cache: 'no-cache' };
  if (method !== 'GET') init.method = method;
  if (body !== undefined) {
    headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(body);
  }
  let res: Response;
  try {
    res = await client.fetchImpl(apiUrl(client.base, path), init);
  } catch {
    throw new SignInError(0, null);
  }
  const text = await res.text();
  let data: unknown = null;
  try {
    data = text.trim() ? JSON.parse(text) : null;
  } catch {
    data = null;
  }
  const obj = data && typeof data === 'object' && !Array.isArray(data) ? (data as Record<string, unknown>) : null;
  if (obj && typeof obj.csrf_token === 'string') client.csrf = obj.csrf_token;
  if (!res.ok) throw new SignInError(res.status, obj);
  // Session changes invalidate cached REST answers (who is signed in, what they may see).
  if (method !== 'GET') client.clearCache();
  return data as T;
}

export interface SessionState {
  signed_in: boolean;
  user: User | null;
  csrf_token: string | null;
  sudo?: boolean;
  two_factor_pending?: boolean;
}

export type SignInResult = { status: 'signed_in'; return_to: string; user: User | null } | { status: 'two_factor_required' };

export interface WebSession {
  id: number;
  ip: string;
  last_ip: string;
  user_agent: string;
  created_at: number;
  accessed_at: number;
  expires_at: number;
  revoked: boolean;
  current: boolean;
  recent: boolean;
  two_factor_verified: boolean;
}

export interface ResetLink {
  login: string;
  two_factor_required: boolean;
  two_factor_passed: boolean;
  hint: string;
}

export const signin = {
  /** `GET /session`: who is signed in, and the CSRF token for the next form. */
  session: (c: Client) => web<SessionState>(c, 'GET', '/session'),
  signIn: (c: Client, login: string, password: string, returnTo?: string) =>
    web<SignInResult>(c, 'POST', '/session', { login, password, ...(returnTo ? { return_to: returnTo } : {}) }),
  signOut: (c: Client) => web<{ status: string }>(c, 'POST', '/logout', {}),
  twoFactor: (c: Client, code: string) => web<SignInResult>(c, 'POST', '/sessions/two-factor', { app_otp: code }),
  recovery: (c: Client, code: string) => web<SignInResult>(c, 'POST', '/sessions/two-factor/recovery', { recovery_code: code }),
  sudoPassword: (c: Client, password: string) => web<{ sudo: boolean }>(c, 'POST', '/sessions/sudo', { sudo_password: password }),
  sudoOtp: (c: Client, code: string) => web<{ sudo: boolean }>(c, 'POST', '/sessions/sudo', { sudo_app_otp: code }),
  inSudo: (c: Client) => web<boolean>(c, 'GET', '/sessions/in_sudo'),
  sessions: (c: Client) => web<{ sessions: WebSession[] }>(c, 'GET', '/settings/sessions'),
  sessionById: (c: Client, id: number | string) => web<WebSession>(c, 'GET', `/settings/sessions/${encodeURIComponent(String(id))}`),
  revoke: (c: Client, id: number) => web<{ revoked: boolean }>(c, 'DELETE', `/sessions/${id}/revoke`, {}),
  revokeOthers: (c: Client) => web<{ revoked: number }>(c, 'DELETE', '/settings/sessions', {}),
  twoFactorStatus: (c: Client) => web<{ enabled: boolean; recovery_codes_left: number }>(c, 'GET', '/settings/two_factor_authentication'),
  twoFactorSetup: (c: Client) => web<{ secret: string; provisioning_uri: string }>(c, 'POST', '/settings/two_factor_authentication/setup', {}),
  twoFactorEnable: (c: Client, otp: string) =>
    web<{ enabled: boolean; recovery_codes: string[] }>(c, 'POST', '/settings/two_factor_authentication/enable', { otp }),
  twoFactorDisable: (c: Client) => web<{ enabled: boolean }>(c, 'POST', '/settings/two_factor_authentication/disable', {}),
  recoveryCodes: (c: Client) => web<{ recovery_codes: string[] }>(c, 'POST', '/settings/two_factor_authentication/recovery_codes', {}),
  requestReset: (c: Client, email: string) => web<{ status: string; message: string }>(c, 'POST', '/password_reset', { email }),
  resetLink: (c: Client, token: string) => web<ResetLink>(c, 'GET', `/password_reset/${encodeURIComponent(token)}`),
  resetTwoFactor: (c: Client, token: string, otp: string) =>
    web<{ two_factor_passed: boolean }>(c, 'POST', `/password_reset/${encodeURIComponent(token)}/2fa`, { otp }),
  resetPassword: (c: Client, token: string, password: string, confirmation: string) =>
    web<{ status: string; message: string }>(c, 'PUT', `/password_reset/${encodeURIComponent(token)}`, {
      password,
      password_confirmation: confirmation,
    }),
};

/** A local path the server returned (`return_to`), or the fallback. */
export function localPath(p: unknown, fallback: string): string {
  return typeof p === 'string' && p.startsWith('/') && !p.startsWith('//') && !p.includes('\\') && !p.startsWith('/login') ? p : fallback;
}
