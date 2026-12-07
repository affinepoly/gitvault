// Web sign-in client, session credentials on API writes, consent form fields. Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';

import { Client, type FetchLike } from './client';
import { request } from './http';
import { localPath, signin, SignInError } from './signin';
import { safeReturnTo } from '../app/navigation';
import { agentSummary, consentFields, redirectOrigin, scopeText, twoFactorPath, type ConsentDecision } from '../views/signin/helpers';

type Init = Parameters<FetchLike>[1];
function fake(status: number, body: unknown) {
  const calls: { url: string; init: Init }[] = [];
  const f: FetchLike = async (url, init) => {
    calls.push({ url, init });
    return new Response(body === undefined ? '' : JSON.stringify(body), { status });
  };
  return Object.assign(f, { calls });
}

test('session writes carry the CSRF header; reads do not; token wins', async () => {
  const f = fake(200, {});
  const c = new Client({ fetch: f });
  c.csrf = 'tok';
  await request(c, 'POST', '/user/starred/a/b');
  await request(c, 'GET', '/user');
  assert.equal(f.calls[0]!.init.headers['Scoped-CSRF-Token'], 'tok');
  assert.equal(f.calls[0]!.init.credentials, 'same-origin');
  assert.equal(f.calls[1]!.init.headers['Scoped-CSRF-Token'], undefined);
  const t = new Client({ fetch: f, getToken: () => 'abc' });
  t.csrf = 'tok';
  await request(t, 'PATCH', '/user');
  assert.equal(f.calls[2]!.init.headers.Authorization, 'token abc');
  assert.equal(f.calls[2]!.init.headers['Scoped-CSRF-Token'], undefined);
});

test('sign-in calls post JSON with the CSRF token and pick up the new one', async () => {
  const f = fake(200, { status: 'signed_in', return_to: '/x', csrf_token: 'new', user: null });
  const c = new Client({ fetch: f });
  c.csrf = 'old';
  const r = await signin.signIn(c, 'dev', 'pw', '/x');
  assert.equal(r.status, 'signed_in');
  assert.equal(f.calls[0]!.url, '/api/session');
  assert.equal(f.calls[0]!.init.method, 'POST');
  assert.equal(f.calls[0]!.init.headers['Scoped-CSRF-Token'], 'old');
  assert.deepEqual(JSON.parse(f.calls[0]!.init.body!), { login: 'dev', password: 'pw', return_to: '/x' });
  assert.equal(c.csrf, 'new');
});

test('errors carry the server message and flags, without the global 401 handler', async () => {
  let unauthorized = 0;
  const c = new Client({ fetch: fake(401, { error: 'Incorrect username or password.' }), onUnauthorized: () => unauthorized++ });
  await assert.rejects(signin.signIn(c, 'a', 'b'), (e: unknown) => e instanceof SignInError && e.status === 401 && e.message === 'Incorrect username or password.');
  assert.equal(unauthorized, 0);
  const s = new Client({ fetch: fake(403, { error: 'Sudo mode required', sudo_required: true }) });
  await assert.rejects(signin.revokeOthers(s), (e: unknown) => e instanceof SignInError && e.sudoRequired);
  const r = new Client({ fetch: fake(422, { error: 'x', errors: ['Password needs at least 1 number'] }) });
  await assert.rejects(signin.resetPassword(r, 't', 'a', 'a'), (e: unknown) => e instanceof SignInError && e.errors[0] === 'Password needs at least 1 number');
  const x = new Client({ fetch: fake(401, { error: 'expired', restart: true }) });
  await assert.rejects(signin.twoFactor(x, '1'), (e: unknown) => e instanceof SignInError && e.restart);
});

test('return_to stays local', () => {
  assert.equal(safeReturnTo('?return_to=%2Fdev%2Fhello'), '/dev/hello');
  for (const bad of ['//evil.test', '/\\evil.test', 'https://evil.test', '/login?x=1']) {
    assert.equal(safeReturnTo(`?return_to=${encodeURIComponent(bad)}`), '/', bad);
    assert.equal(localPath(bad, '/'), '/', bad);
  }
  assert.equal(localPath('/dev/hello/issues', '/'), '/dev/hello/issues');
  assert.equal(twoFactorPath('?return_to=%2Fsettings'), '/sessions/two-factor?return_to=%2Fsettings');
  assert.equal(twoFactorPath('', true), '/sessions/two-factor/recovery');
});

const decision: ConsentDecision = {
  decision: 'consent',
  client_id: 'cid',
  app_name: 'App',
  github_app: false,
  scopes: ['repo', 'user'],
  authorized_scopes: null,
  redirect_uri: 'https://app.example/cb',
  redirect_uri_specified: false,
  state: 'st',
  rate_limited: false,
};

test('consent form fields', () => {
  const f = consentFields(decision, '?client_id=cid&code_challenge=ch&code_challenge_method=S256&scope=repo', 'csrf');
  assert.deepEqual(f, [
    ['client_id', 'cid'],
    ['state', 'st'],
    ['code_challenge', 'ch'],
    ['code_challenge_method', 'S256'],
    ['scope', 'repo user'],
    ['authenticity_token', 'csrf'],
  ]);
  const g = consentFields({ ...decision, redirect_uri_specified: true, state: null }, '?redirect_uri=https%3A%2F%2Fapp.example%2Fcb%2Fsub', null);
  assert.deepEqual(g.slice(0, 3), [
    ['client_id', 'cid'],
    ['redirect_uri', 'https://app.example/cb/sub'],
    ['redirect_uri_specified', 'true'],
  ]);
  assert.deepEqual(g.at(-1), ['authenticity_token', '']);
  assert.equal(redirectOrigin('https://app.example/cb?x=1'), 'https://app.example');
  assert.equal(scopeText('repo'), 'Full control of private repositories');
  assert.equal(scopeText('custom:thing'), 'custom:thing');
});

test('user agent summary', () => {
  assert.equal(agentSummary('Mozilla/5.0 (X11; Linux x86_64; rv:120.0) Gecko/20100101 Firefox/120.0'), 'Firefox on Linux');
  assert.equal(agentSummary(''), 'Unknown browser');
});
