// Tests for the client-side rebuild of the legacy branches payloads (data.ts).
import { describe, expect, it } from 'vitest';
import type { Commit, ShortBranch } from '../../api';
import { branchesFor, filterByName, sortBranches, toBranch, type BranchesPayload } from './data';

const loc = { owner: 'dev', repo: 'hello' };
const now = new Date('2026-12-06T00:00:00Z');

function short(name: string, isProtected = false): ShortBranch {
  return { name, commit: { sha: `${name}-sha`, url: '' }, protected: isProtected };
}

function head(date: string, login?: string): Commit {
  const actor = { name: login ?? 'Someone', email: 'x@example.invalid', date };
  return {
    sha: 's',
    node_id: '',
    url: '',
    html_url: '',
    parents: [],
    commit: { author: actor, committer: actor, message: 'm', tree: { sha: 't', url: '' }, url: '', comment_count: 0 },
    author: login ? { login } : null,
  } as Commit;
}

function payload(): BranchesPayload {
  const all = sortBranches([
    toBranch(loc, short('old'), head('2026-01-01T00:00:00Z', 'me'), 'main'),
    toBranch(loc, short('main', true), head('2026-12-01T00:00:00Z'), 'main'),
    toBranch(loc, short('feature/new'), head('2026-12-05T00:00:00Z', 'me'), 'main'),
    toBranch(loc, short('fix'), head('2026-11-01T00:00:00Z', 'other'), 'main'),
    toBranch(loc, short('unknown'), undefined, 'main'),
  ]);
  return { default: all.find((b) => b.isDefault), all };
}

describe('branches payload', () => {
  it('maps REST branches and head commits', () => {
    const b = toBranch(loc, short('feature/x', true), head('2026-12-05T00:00:00Z', 'me'), 'main');
    expect(b.path).toBe('/dev/hello/tree/feature/x');
    expect(b.protectedByBranchProtections).toBe(true);
    expect(b.author).toEqual({ login: 'me', name: 'me', path: '/me', avatarUrl: '' });
    expect(b.authoredDate).toBe('2026-12-05T00:00:00Z');
  });

  it('puts the default branch first, then newest first', () => {
    expect(payload().all.map((b) => b.name)).toEqual(['main', 'feature/new', 'fix', 'old', 'unknown']);
  });

  it('splits active and stale at three months, without the default branch', () => {
    expect(branchesFor('active', payload(), 'me', now).map((b) => b.name)).toEqual(['feature/new', 'fix']);
    expect(branchesFor('stale', payload(), 'me', now).map((b) => b.name)).toEqual(['old', 'unknown']);
    expect(branchesFor('all', payload(), 'me', now)).toHaveLength(5);
  });

  it('lists your branches only with a signed-in user', () => {
    expect(branchesFor('yours', payload(), 'me', now).map((b) => b.name)).toEqual(['feature/new', 'old']);
    expect(branchesFor('yours', payload(), undefined, now)).toEqual([]);
  });

  it('filters by name, ignoring case', () => {
    expect(filterByName(payload().all, ' FEAT ').map((b) => b.name)).toEqual(['feature/new']);
    expect(filterByName(payload().all, '')).toHaveLength(5);
  });
});
