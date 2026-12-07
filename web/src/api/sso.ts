/**
 * Organization and enterprise single sign-on (crates/api/gitvault-web-sso): what the SSO prompt
 * shows, recovery codes, token authorization and the SAML provider settings. Like web sign-in,
 * these are web paths answering JSON with the session cookie; writes carry the session's CSRF token
 * (see `web` in ./signin). Starting a sign-in is not a fetch: the browser posts a form to
 * `initiatePath` and follows the redirect to the identity provider.
 */
import { web } from './signin';
import type { Client } from './client';

/** `orgs` (organization login) or `enterprises` (enterprise id). */
export type SsoKind = 'orgs' | 'enterprises';

export interface SsoStatus {
  name: string;
  path: string;
  kind: 'organization' | 'enterprise';
  protocol: 'saml' | 'oidc' | null;
  enforced: boolean;
  linked: boolean;
  active: boolean;
  admin: boolean;
  authorization: null | { valid: boolean; credential_type?: string };
}

/** An organization whose enterprise has SSO signs in there. */
export type SsoStatusAnswer = SsoStatus | { redirect: string };

export interface SamlProviderSettings {
  service_provider: { entity_id: string; acs_url: string; metadata_url: string };
  provider: null | {
    sso_url: string;
    issuer: string | null;
    idp_certificate: string;
    signature_method: string;
    digest_method: string;
    enforced: boolean;
    session_length_in_minutes: number | null;
    updated_at: number;
  };
  recovery_codes_remaining: number;
  /** New codes, present only in the answer that issued them. */
  recovery_codes?: string[];
}

export interface SamlProviderFields {
  sso_url: string;
  issuer: string;
  idp_certificate: string;
  signature_method: string;
  digest_method: string;
  enforced: boolean;
}

/** Signature methods, as the legacy select lists them. */
export const SIGNATURE_METHODS: [string, string][] = [
  ['RSA-SHA1', 'http://www.w3.org/2001/04/xmldsig-more#rsa-sha1'],
  ['RSA-SHA256', 'http://www.w3.org/2001/04/xmldsig-more#rsa-sha256'],
  ['RSA-SHA384', 'http://www.w3.org/2001/04/xmldsig-more#rsa-sha384'],
  ['RSA-SHA512', 'http://www.w3.org/2001/04/xmldsig-more#rsa-sha512'],
];

/** Digest methods, as the legacy select lists them. */
export const DIGEST_METHODS: [string, string][] = [
  ['SHA1', 'http://www.w3.org/2000/09/xmldsig#sha1'],
  ['SHA256', 'http://www.w3.org/2001/04/xmlenc#sha256'],
  ['SHA384', 'http://www.w3.org/2001/04/xmlenc#sha384'],
  ['SHA512', 'http://www.w3.org/2001/04/xmlenc#sha512'],
];

/** What `?error=` on the SSO page means (the server redirects there when a sign-in fails). */
export const SSO_ERRORS: Record<string, string> = {
  unsuccessful: 'Unsuccessful SAML authentication.',
  invalid: 'Unable to authenticate your SAML session (invalid SAML message). Please try again or contact your organization administrator.',
  conflict: 'This single sign-on identity is already linked to a different account. Contact your organization administrator.',
  expired: 'Your single sign-on request expired. Please try again.',
  not_configured: 'Single sign-on is not configured.',
};

const seg = (s: string) => encodeURIComponent(s);
const base = (kind: SsoKind, name: string) => `/${kind}/${seg(name)}`;

/** The form action that starts a sign-in (posted by the browser, not fetched). */
export function initiatePath(kind: SsoKind, name: string, protocol: 'saml' | 'oidc'): string {
  return `${base(kind, name)}/${protocol}/initiate`;
}

/** The SSO page of an organization or enterprise. */
export function ssoPagePath(kind: SsoKind, name: string): string {
  return `${base(kind, name)}/sso`;
}

/**
 * The SSO page from an `X-GitVault-SSO: required; url=...` header, as a local path with
 * `return_to` set to `here` when the server left it out; `null` for anything else (a bare
 * `required`, a path that is not an SSO page). Only the path is used: the URL carries the server's
 * web base, which may differ from the app's origin (development proxy), and the app never leaves
 * its own origin here.
 */
export function ssoRequiredPath(header: string | null, here: string, origin = typeof location !== 'undefined' ? location.origin : 'http://localhost'): string | null {
  if (!header) return null;
  const m = /^\s*required\s*;\s*url=(\S+)\s*$/i.exec(header);
  if (!m) return null;
  let u: URL;
  try {
    u = new URL(m[1]!, origin);
  } catch {
    return null;
  }
  if (!/^\/(orgs|enterprises)\/[^/]+\/sso$/.test(u.pathname)) return null;
  if (!u.searchParams.get('return_to') && here.startsWith('/') && !here.startsWith('//')) u.searchParams.set('return_to', here);
  return `${u.pathname}${u.search}`;
}

export const sso = {
  status: (c: Client, kind: SsoKind, name: string, authorizationRequest?: string | null) =>
    web<SsoStatusAnswer>(
      c,
      'GET',
      `${base(kind, name)}/sso_status${authorizationRequest ? `?authorization_request=${encodeURIComponent(authorizationRequest)}` : ''}`,
    ),
  recover: (c: Client, kind: SsoKind, name: string, code: string) =>
    web<{ status: string; message: string }>(c, 'POST', `${base(kind, name)}/saml/recover`, { recovery_code: code }),
  authorize: (c: Client, kind: SsoKind, name: string, request: string) =>
    web<{ status: string; credential_type: string }>(c, 'POST', `${base(kind, name)}/sso/authorize`, { authorization_request: request }),
  samlSettings: (c: Client, org: string) => web<SamlProviderSettings>(c, 'GET', `/organizations/${seg(org)}/settings/saml_provider`),
  saveSaml: (c: Client, org: string, f: SamlProviderFields) =>
    web<SamlProviderSettings>(c, 'PUT', `/organizations/${seg(org)}/settings/saml_provider`, {
      sso_url: f.sso_url,
      issuer: f.issuer,
      idp_certificate: f.idp_certificate,
      signature_method: f.signature_method,
      digest_method: f.digest_method,
      enforced: f.enforced ? '1' : '0',
    }),
  deleteSaml: (c: Client, org: string) => web<{ status: string }>(c, 'DELETE', `/organizations/${seg(org)}/settings/saml_provider`, {}),
  regenerateCodes: (c: Client, org: string) =>
    web<{ recovery_codes: string[]; recovery_codes_remaining: number }>(c, 'POST', `/organizations/${seg(org)}/settings/saml_provider/regenerate_recovery_codes`, {}),
};
