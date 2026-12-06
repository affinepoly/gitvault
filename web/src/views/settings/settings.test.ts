import { describe, expect, test } from 'vitest';

import { collaboratorRole, emailAddressError, invitationRole, type Collaborator, type Invitation, type RepoTeam } from '../../api/settings/repo';
import type { Repo } from '../../api/types';
import { accessEntries, filterEntries } from './access/access-entries';
import { confirmMatches, mergeMessageOption, mergeMessageUpdate, mergeMethodWarning, squashMessageOption, squashMessageUpdate, MERGE_MESSAGE_OPTIONS, SQUASH_MESSAGE_OPTIONS } from './general/merge-messages';
import { selectedSettingsItem, settingsNav, settingsSubPath } from './settings-nav';

const loc = { owner: 'affinepoly', repo: 'gitvault' };
const repo = { id: 1, name: 'gitvault', full_name: 'affinepoly/gitvault', description: null, private: false, default_branch: 'main', html_url: '', owner: { login: 'affinepoly', type: 'User' } } as Repo;

describe('settings navigation', () => {
  const groups = settingsNav(loc, repo);
  test('sub path after /settings', () => {
    expect(settingsSubPath('/affinepoly/gitvault/settings', loc)).toBe('');
    expect(settingsSubPath('/affinepoly/gitvault/settings/hooks/3/', loc)).toBe('hooks/3');
    expect(settingsSubPath('/other/x/settings/hooks', loc)).toBe('');
  });
  test('selected item by longest prefix', () => {
    expect(selectedSettingsItem(groups, '')).toBe('general');
    expect(selectedSettingsItem(groups, 'transfer')).toBe('general');
    expect(selectedSettingsItem(groups, 'hooks/12/deliveries')).toBe('hooks');
    expect(selectedSettingsItem(groups, 'actions')).toBe('actions-general');
    expect(selectedSettingsItem(groups, 'actions/runners')).toBe('actions-runners');
    expect(selectedSettingsItem(groups, 'variables/actions/new')).toBe('secrets-actions');
    expect(selectedSettingsItem(groups, 'branch_protection_rules/new')).toBe('branches');
    expect(selectedSettingsItem(groups, 'rules/7')).toBe('rulesets');
    expect(selectedSettingsItem(groups, 'key_links')).toBe('key-links');
    expect(selectedSettingsItem(groups, 'nope')).toBeNull();
  });
  test('labels depend on the owner type', () => {
    const items = (r: Repo) => settingsNav(loc, r).flatMap((g) => g.items.map((i) => i.label));
    expect(items(repo)).toContain('Collaborators');
    expect(items(repo)).not.toContain('Custom properties');
    const org = { ...repo, owner: { login: 'acme', type: 'Organization' } };
    expect(items(org)).toContain('Collaborators and teams');
    expect(items(org)).toContain('Custom properties');
  });
});

describe('merge settings', () => {
  test('commit message options round-trip through the REST fields', () => {
    for (const [o] of MERGE_MESSAGE_OPTIONS) expect(mergeMessageOption(mergeMessageUpdate(o) as never)).toBe(o);
    for (const [o] of SQUASH_MESSAGE_OPTIONS) expect(squashMessageOption(squashMessageUpdate(o) as never)).toBe(o);
  });
  test('defaults when the fields are missing', () => {
    expect(mergeMessageOption({})).toBe('use_default_merge_title_and_body');
    expect(squashMessageOption({})).toBe('use_default_squash_title_and_body');
  });
  test('the last merge method cannot be turned off', () => {
    const r = { allow_merge_commit: true, allow_squash_merge: false, allow_rebase_merge: false };
    expect(mergeMethodWarning(r, { allow_merge_commit: false })).toBe('You must select at least one option');
    expect(mergeMethodWarning(r, { allow_squash_merge: true })).toBeNull();
  });
  test('typed confirmation is case-insensitive and trimmed', () => {
    expect(confirmMatches(' AffinePoly/GitVault ', 'affinepoly/gitvault')).toBe(true);
    expect(confirmMatches('affinepoly/gitvaul', 'affinepoly/gitvault')).toBe(false);
  });
});

describe('access entries', () => {
  const user = (login: string, role: string): Collaborator => ({ login, id: login.length, role_name: role });
  const inv: Invitation = { id: 5, invitee: { login: 'erin', id: 9 }, inviter: null, permissions: 'write', created_at: '' };
  const team: RepoTeam = { id: 3, name: 'Core', slug: 'core', permission: 'maintain' };
  test('roles from role_name, permissions and invitation names', () => {
    expect(collaboratorRole({ role_name: 'write' })).toBe('push');
    expect(collaboratorRole({ permissions: { admin: false, maintain: true, push: true, pull: true } })).toBe('maintain');
    expect(collaboratorRole({})).toBe('pull');
    expect(invitationRole('read')).toBe('pull');
  });
  test('owner of a personal repository is skipped; users, invitations, teams in order', () => {
    const d = { collaborators: [user('zed', 'read'), user('affinepoly', 'admin'), user('alice', 'write')], invitations: [inv], teams: [team] };
    expect(accessEntries(d, 'affinepoly', false).map((e) => e.login)).toEqual(['alice', 'zed', 'erin', 'core']);
    expect(accessEntries(d, 'affinepoly', true).map((e) => e.login)).toContain('affinepoly');
  });
  test('type filter and search', () => {
    const entries = accessEntries({ collaborators: [user('alice', 'write'), user('bob', 'read')], invitations: [inv], teams: [team] }, 'x', true);
    expect(filterEntries(entries, 'pending_invitations', '').map((e) => e.login)).toEqual(['erin']);
    expect(filterEntries(entries, 'teams', '').map((e) => e.login)).toEqual(['core']);
    expect(filterEntries(entries, 'all', 'AL').map((e) => e.login)).toEqual(['alice']);
    expect(filterEntries(entries, 'all', 'cor').map((e) => e.login)).toEqual(['core']);
  });
});

describe('email notifications', () => {
  test('address validation as the legacy hook form', () => {
    expect(emailAddressError('')).toMatch(/blank/);
    expect(emailAddressError('a@b.c d@e.f')).toBeNull();
    expect(emailAddressError('a@b.c d@e.f g@h.i')).toMatch(/at most two/);
    expect(emailAddressError('nope')).toMatch(/not a valid/);
  });
});
