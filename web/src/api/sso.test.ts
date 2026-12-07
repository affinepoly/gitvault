// Single sign-on client: status, recovery, settings, and the `X-GitVault-SSO` answer. Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';

import { Client, type FetchLike } from './client';
import { request } from './http';
import { SignInError } from './signin';
import { initiatePath, sso, ssoPagePath, ssoRequiredPath } from './sso';

type Init = Parameters<FetchLike>[1];
function fake(status: number, body: unknown, headers: Record<string, string> = {}) {
  const calls: { url: string; init: Init }[] = [];
  const f: FetchLike = async (url, init) => {
    calls.push({ url, init });
    return new Response(body === undefined ? '' : JSON.stringify(body), { status, headers });
  };
  return Object.assign(f, { calls });
}

test('status reads the SSO state of the organization, with the authorization request', async () => {
  const f = fake(200, { name: 'acme', protocol: 'saml', active: false, admin: true, authorization: null });
  const c = new Client({ fetch: f });
  const s = await sso.status(c, 'orgs', 'acme', 'tok/en+');
  assert.equal(f.calls[0]!.url, '/api/orgs/acme/sso_status?authorization_request=tok%2Fen%2B');
  assert.equal(f.calls[0]!.init.method, undefined);
  assert.ok(!('redirect' in s) && s.protocol === 'saml');
  await sso.status(c, 'enterprises', '7');
  assert.equal(f.calls[1]!.url, '/api/enterprises/7/sso_status');
});

test('recovery posts the code with the CSRF token; a wrong code is the server message', async () => {
  const ok = fake(200, { status: 'recovered', message: 'Your recovery code was accepted.' });
  const c = new Client({ fetch: ok });
  c.csrf = 'tok';
  const r = await sso.recover(c, 'orgs', 'acme', 'abcde-12345');
  assert.equal(r.message, 'Your recovery code was accepted.');
  assert.equal(ok.calls[0]!.url, '/api/orgs/acme/saml/recover');
  assert.equal(ok.calls[0]!.init.headers['Scoped-CSRF-Token'], 'tok');
  assert.deepEqual(JSON.parse(ok.calls[0]!.init.body!), { recovery_code: 'abcde-12345' });
  const bad = new Client({ fetch: fake(422, { error: 'Your recovery code was invalid.' }) });
  await assert.rejects(sso.recover(bad, 'orgs', 'acme', 'x'), (e: unknown) => e instanceof SignInError && e.message === 'Your recovery code was invalid.');
});

test('settings writes send the form fields and report sudo_required', async () => {
  const f = fake(200, { service_provider: { entity_id: 'e', acs_url: 'a', metadata_url: 'm' }, provider: null, recovery_codes_remaining: 16, recovery_codes: ['a'] });
  const c = new Client({ fetch: f });
  await sso.saveSaml(c, 'acme', { sso_url: 'https://idp/sso', issuer: '', idp_certificate: 'PEM', signature_method: 's', digest_method: 'd', enforced: true });
  assert.equal(f.calls[0]!.url, '/api/organizations/acme/settings/saml_provider');
  assert.equal(f.calls[0]!.init.method, 'PUT');
  assert.equal(JSON.parse(f.calls[0]!.init.body!).enforced, '1');
  const sudo = new Client({ fetch: fake(403, { error: 'Sudo mode required', sudo_required: true }) });
  await assert.rejects(sso.deleteSaml(sudo, 'acme'), (e: unknown) => e instanceof SignInError && e.sudoRequired);
});

test('paths are encoded', () => {
  assert.equal(initiatePath('orgs', 'a b', 'saml'), '/orgs/a%20b/saml/initiate');
  assert.equal(initiatePath('enterprises', '3', 'oidc'), '/enterprises/3/oidc/initiate');
  assert.equal(ssoPagePath('orgs', 'acme'), '/orgs/acme/sso');
});

test('X-GitVault-SSO: only SSO page paths, with return_to filled in', () => {
  const o = 'https://gv.test';
  assert.equal(ssoRequiredPath('required; url=https://gv.test/orgs/acme/sso?return_to=', '/acme/hello', o), '/orgs/acme/sso?return_to=%2Facme%2Fhello');
  assert.equal(ssoRequiredPath('required; url=/orgs/acme/sso?authorization_request=x', '/here', o), '/orgs/acme/sso?authorization_request=x&return_to=%2Fhere');
  assert.equal(ssoRequiredPath('required; url=/orgs/acme/sso?return_to=%2Fkeep', '/here', o), '/orgs/acme/sso?return_to=%2Fkeep');
  // Only the path counts (the server's web base may differ from the app's origin).
  assert.equal(ssoRequiredPath('required; url=http://127.0.0.1:8111/orgs/acme/sso', '/x', o), '/orgs/acme/sso?return_to=%2Fx');
  assert.equal(ssoRequiredPath('required', '/x', o), null);
  assert.equal(ssoRequiredPath('required; url=https://gv.test/orgs/a/b/sso', '/x', o), null);
  assert.equal(ssoRequiredPath('required; url=/settings', '/x', o), null);
  assert.equal(ssoRequiredPath('partial-results; organizations=1', '/x', o), null);
  assert.equal(ssoRequiredPath(null, '/x', o), null);
});

test('a 403 with X-GitVault-SSO reaches onSsoRequired; other 403s do not', async () => {
  const seen: string[] = [];
  const c = new Client({
    fetch: fake(403, { message: 'Resource protected by organization SAML enforcement.' }, { 'X-GitVault-SSO': 'required; url=/orgs/acme/sso' }),
    onSsoRequired: (h) => seen.push(h),
  });
  await assert.rejects(request(c, 'GET', '/repos/acme/x'));
  await assert.rejects(c.get('/repos/acme/x'));
  assert.deepEqual(seen, ['required; url=/orgs/acme/sso', 'required; url=/orgs/acme/sso']);
  const plain = new Client({ fetch: fake(403, { message: 'Forbidden' }), onSsoRequired: (h) => seen.push(h) });
  await assert.rejects(plain.get('/x'));
  assert.equal(seen.length, 2);
});
