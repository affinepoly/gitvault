import { expect, test } from 'vitest';
import type { Repository } from '../../api/users';
import { toRepositoryItem } from './repository-item';

const repo = (over: Partial<Repository>) =>
  ({ id: 1, name: 'r', full_name: 'o/r', owner: { login: 'o', id: 1 }, private: false, fork: false, forks_count: 0, stargazers_count: 0, created_at: '2026-01-01T00:00:00Z', updated_at: '2026-06-01T00:00:00Z', pushed_at: null, ...over }) as unknown as Repository;

test('repo card: Created with created_at until pushed, then Updated with pushed_at', () => {
  expect(toRepositoryItem(repo({})).lastUpdated).toEqual({ hasBeenPushedTo: false, timestamp: '2026-01-01T00:00:00Z' });
  expect(toRepositoryItem(repo({ pushed_at: '2026-07-01T00:00:00Z' })).lastUpdated).toEqual({ hasBeenPushedTo: true, timestamp: '2026-07-01T00:00:00Z' });
});
