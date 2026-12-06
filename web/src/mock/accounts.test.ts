import { describe, expect, it } from 'vitest';
import { findMockRoute, toResponse } from './index';
import './accounts';

async function call(method: string, pathAndQuery: string, body?: unknown) {
  const url = new URL(`http://localhost/api${pathAndQuery}`);
  const hit = findMockRoute(method, url.pathname.slice(4));
  if (!hit) throw new Error(`no mock for ${method} ${pathAndQuery}`);
  const res = toResponse(await hit.route.handler(hit.match, url, body === undefined ? undefined : { body: JSON.stringify(body) }));
  return { status: res.status, body: res.status === 200 ? ((await res.json()) as unknown) : null, link: res.headers.get('Link') };
}

describe('account fixtures', () => {
  it('lists a user repositories with paging links', async () => {
    const r = await call('GET', '/users/dev/repos?per_page=2');
    expect((r.body as unknown[]).length).toBe(2);
    expect(r.link).toContain('rel="next"');
  });

  it('filters search by qualifiers', async () => {
    const r = (await call('GET', '/search/issues?q=is:pr+is:open+author:alice')).body as { total_count: number; items: { number: number }[] };
    expect(r.items.map((i) => i.number)).toEqual([412]);
    const u = (await call('GET', '/search/users?q=type:org')).body as { items: { login: string }[] };
    expect(u.items.map((i) => i.login).sort()).toEqual(['acme', 'octo-labs']);
  });

  it('marks notification threads read and done', async () => {
    const before = (await call('GET', '/notifications')).body as { id: string }[];
    const first = before[0]!.id;
    expect((await call('PATCH', `/notifications/threads/${first}`)).status).toBe(205);
    const unread = (await call('GET', '/notifications')).body as { id: string }[];
    expect(unread.some((t) => t.id === first)).toBe(false);
    expect(((await call('GET', '/notifications?all=true')).body as { id: string }[]).some((t) => t.id === first)).toBe(true);
    expect((await call('DELETE', `/notifications/threads/${first}`)).status).toBe(204);
    expect(((await call('GET', '/notifications?all=true')).body as { id: string }[]).some((t) => t.id === first)).toBe(false);
  });
});
