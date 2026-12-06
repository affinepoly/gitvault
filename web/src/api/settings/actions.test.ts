import { test } from 'vitest';
import assert from 'node:assert/strict';
import { branchPolicyFor, branchPolicyKind, credentialNameError, matchesPattern } from './actions';

test('deployment policy patterns follow fnmatch: * stays within a segment, ** crosses', () => {
  assert.ok(matchesPattern('main', 'main'));
  assert.ok(!matchesPattern('main', 'main2'));
  assert.ok(matchesPattern('release/*', 'release/v1'));
  assert.ok(!matchesPattern('release/*', 'release/v1/hotfix'));
  assert.ok(matchesPattern('release/**', 'release/v1/hotfix'));
  assert.ok(matchesPattern('v?.*', 'v1.2'));
  assert.ok(matchesPattern('feature-[ab]', 'feature-a'));
  assert.ok(!matchesPattern('feature-[ab]', 'feature-c'));
  assert.ok(matchesPattern('a.b', 'a.b'));
  assert.ok(!matchesPattern('a.b', 'axb'));
});

test('branch policy menu values map to and from the REST policy object', () => {
  for (const k of ['all-branches', 'protected-branches', 'selected-branches-and-tags'] as const) assert.equal(branchPolicyKind(branchPolicyFor(k)), k);
  assert.equal(branchPolicyKind(null), 'all-branches');
  assert.equal(branchPolicyKind({ protected_branches: false, custom_branch_policies: false }), 'all-branches');
});

test('secret and variable names follow the legacy rules', () => {
  assert.equal(credentialNameError('NODE_VERSION', 'variable'), null);
  assert.equal(credentialNameError('_x1', 'secret'), null);
  assert.match(credentialNameError('', 'secret') ?? '', /required/);
  assert.match(credentialNameError('MY VAR', 'variable') ?? '', /alphanumeric/);
  assert.match(credentialNameError('1ABC', 'variable') ?? '', /number/);
  assert.match(credentialNameError('gitvault_token', 'secret') ?? '', /GITVAULT_/);
});
