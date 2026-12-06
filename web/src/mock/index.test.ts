import { describe, expect, it } from 'vitest';
import { findMockRoute, registerMockRoutes, toResponse } from './index';

describe('mock routes', () => {
  registerMockRoutes([
    { method: 'GET', path: /^\/users\/([^/]+)$/, handler: (m) => ({ status: 200, body: { login: m[1] } }) },
    { method: 'DELETE', path: /^\/notifications\/threads\/(\d+)$/, handler: () => ({ status: 204 }) },
  ]);

  it('matches by method and path', async () => {
    const hit = findMockRoute('get', '/users/octo');
    expect(hit?.match[1]).toBe('octo');
    expect(findMockRoute('POST', '/users/octo')).toBeNull();
    expect(findMockRoute('GET', '/users/octo/repos')).toBeNull();
    const res = toResponse(await hit!.route.handler(hit!.match, new URL('http://x/api/users/octo')));
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ login: 'octo' });
  });

  it('returns empty bodies for 204', async () => {
    const hit = findMockRoute('DELETE', '/notifications/threads/1');
    const res = toResponse(await hit!.route.handler(hit!.match, new URL('http://x/')));
    expect(res.status).toBe(204);
    expect(await res.text()).toBe('');
  });
});
