/** Pure helpers of the sign-in pages (no React, so unit tests import them directly). */
import { safeReturnTo } from '../../app/navigation';

/** `/sessions/two-factor`, carrying the page to return to. */
export function twoFactorPath(search: string, recovery = false): string {
  const r = safeReturnTo(search);
  const base = recovery ? '/sessions/two-factor/recovery' : '/sessions/two-factor';
  return r === '/' ? base : `${base}?return_to=${encodeURIComponent(r)}`;
}

export interface ConsentDecision {
  decision: 'consent';
  client_id: string;
  app_name: string;
  github_app: boolean;
  scopes: string[];
  authorized_scopes: string[] | null;
  redirect_uri: string;
  redirect_uri_specified: boolean;
  state: string | null;
  rate_limited: boolean;
  app_url?: string;
  owner_login?: string | null;
  user_login?: string | null;
}

export type Decision = ConsentDecision | { decision: 'invalid_redirect_uri'; rejection_reason: string | null };

/** Plain words for the classic scopes (docs "Scopes for OAuth apps"). */
const SCOPE_TEXT: Record<string, string> = {
  repo: 'Full control of private repositories',
  'repo:status': 'Access commit status',
  repo_deployment: 'Access deployment status',
  public_repo: 'Access public repositories',
  'repo:invite': 'Access repository invitations',
  'security_events': 'Read and write security events',
  user: 'Update all user data',
  'read:user': 'Read all user profile data',
  'user:email': 'Access user email addresses (read-only)',
  'user:follow': 'Follow and unfollow users',
  gist: 'Create gists',
  notifications: 'Access notifications',
  'read:org': 'Read org and team membership, read org projects',
  'write:org': 'Read and write org and team membership, read and write org projects',
  'admin:org': 'Full control of orgs and teams, read and write org projects',
  workflow: 'Update GitVault Action workflows',
  'read:discussion': 'Read team discussions',
  'write:discussion': 'Read and write team discussions',
  'read:public_key': 'Read user public keys',
  'write:public_key': 'Write user public keys',
  'admin:public_key': 'Full control of user public keys',
  'read:gpg_key': 'Read user GPG keys',
  'write:gpg_key': 'Write user GPG keys',
  'admin:gpg_key': 'Full control of user GPG keys',
  'admin:repo_hook': 'Full control of repository hooks',
  'admin:org_hook': 'Full control of organization hooks',
  delete_repo: 'Delete repositories',
  'read:packages': 'Download packages',
  'write:packages': 'Upload packages',
  'delete:packages': 'Delete packages',
  project: 'Full control of projects',
  'read:project': 'Read access of projects',
  codespace: 'Full control of codespaces',
};

export function scopeText(scope: string): string {
  return SCOPE_TEXT[scope] ?? scope;
}

/** `https://app.example/cb?x` → `https://app.example` (legacy `application_redirect_origin`). */
export function redirectOrigin(uri: string): string {
  try {
    return new URL(uri).origin;
  } catch {
    return uri;
  }
}

/** The hidden fields of the consent form (`view.oauth_params` plus `scope`). */
export function consentFields(d: ConsentDecision, search: string, csrf: string | null): [string, string][] {
  const q = new URLSearchParams(search);
  const out: [string, string][] = [['client_id', d.client_id]];
  if (d.redirect_uri_specified) {
    out.push(['redirect_uri', q.get('redirect_uri') ?? d.redirect_uri]);
    out.push(['redirect_uri_specified', 'true']);
  }
  if (d.state !== null && d.state !== undefined) out.push(['state', d.state]);
  for (const k of ['code_challenge', 'code_challenge_method', 'login', 'prompt']) {
    const v = q.get(k);
    if (v) out.push([k, v]);
  }
  out.push(['scope', d.scopes.join(' ')]);
  out.push(['authenticity_token', csrf ?? '']);
  return out;
}

/** A short browser and platform summary of a user agent ("Firefox on Linux"). */
export function agentSummary(ua: string): string {
  if (!ua) return 'Unknown browser';
  const browser = /Edg\//.test(ua)
    ? 'Edge'
    : /Firefox\//.test(ua)
      ? 'Firefox'
      : /Chrome\//.test(ua)
        ? 'Chrome'
        : /Safari\//.test(ua)
          ? 'Safari'
          : /curl\//.test(ua)
            ? 'curl'
            : 'Unknown browser';
  const os = /Windows/.test(ua) ? 'Windows' : /Mac OS X|Macintosh/.test(ua) ? 'macOS' : /Android/.test(ua) ? 'Android' : /iPhone|iPad/.test(ua) ? 'iOS' : /Linux/.test(ua) ? 'Linux' : '';
  return os ? `${browser} on ${os}` : browser;
}

