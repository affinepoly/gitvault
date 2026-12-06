import { describe, expect, it } from 'vitest';
import { Client } from './client';
import { qs } from './http';
import { repoFromUrl, searchIssues } from './search';
import { userRepos } from './users';
import { notifications } from './notifications';

function recorder() {
  const urls: string[] = [];
  const api = new Client({
    base: '/api',
    fetch: async (input) => {
      urls.push(input);
      return new Response(JSON.stringify({ total_count: 0, incomplete_results: false, items: [] }), { status: 200 });
    },
  });
  return { api, urls };
}

describe('account and search clients', () => {
  it('builds query strings without empty values', () => {
    expect(qs({ a: 1, b: undefined, c: '', d: false, e: 'x y' })).toBe('?a=1&d=false&e=x+y');
    expect(qs({})).toBe('');
  });

  it('uses the legacy public paths', async () => {
    const { api, urls } = recorder();
    await userRepos(api, 'dev', { page: 2 });
    await searchIssues(api, 'is:open author:dev', { sort: 'updated' });
    await notifications(api, { all: true });
    expect(urls).toEqual([
      '/api/users/dev/repos?type=owner&sort=full_name&per_page=30&page=2',
      '/api/search/issues?q=is%3Aopen+author%3Adev&per_page=10&sort=updated',
      '/api/notifications?per_page=50&all=true',
    ]);
  });

  it('reads owner and name from repository_url', () => {
    expect(repoFromUrl('https://api.example/repos/acme/web')).toEqual({ owner: 'acme', name: 'web' });
  });
});
