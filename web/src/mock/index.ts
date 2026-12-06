/**
 * Dev-only mock layer shared by all views. With `VITE_GITVAULT_MOCK=1`,
 * `installMockFetch()` wraps `window.fetch`: requests under `/api` whose path
 * (after the `/api` prefix) and method match a registered route get the mock
 * response; everything else falls through to the real fetch, so endpoints that
 * are mounted on the server keep working. Without the flag nothing changes.
 *
 * Each feature registers its own routes (`registerMockRoutes`) from a module
 * under `src/mock/`; fixtures never contain tokens.
 */
export type MockResponse = { status: number; body?: unknown; headers?: Record<string, string> };
export type MockRoute = {
  method: string;
  path: RegExp;
  handler: (match: RegExpMatchArray, url: URL, init?: RequestInit) => MockResponse | Promise<MockResponse>;
};

const routes: MockRoute[] = [];
let installed = false;

export function registerMockRoutes(more: MockRoute[]): void {
  routes.push(...more);
}

/** The route matching `method` and `path` (API path without `/api`), if any. */
export function findMockRoute(method: string, path: string): { route: MockRoute; match: RegExpMatchArray } | null {
  const m = method.toUpperCase();
  for (const route of routes) {
    if (route.method.toUpperCase() !== m) continue;
    const match = path.match(route.path);
    if (match) return { route, match };
  }
  return null;
}

/** Build a `Response` from a mock result (JSON body, legacy content type). */
export function toResponse(r: MockResponse): Response {
  const headers = new Headers({ 'Content-Type': 'application/json; charset=utf-8', ...r.headers });
  const empty = r.status === 204 || r.status === 205 || r.status === 304 || r.body === undefined;
  return new Response(empty ? null : JSON.stringify(r.body), { status: r.status, headers });
}

export const mockEnabled = (): boolean => import.meta.env.VITE_GITVAULT_MOCK === '1';

export function installMockFetch(): void {
  if (!mockEnabled() || installed || typeof window === 'undefined') return;
  installed = true;
  const realFetch = window.fetch.bind(window);
  window.fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const raw = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    const url = new URL(raw, window.location.href);
    const method = init?.method ?? (input instanceof Request ? input.method : 'GET');
    if (url.origin === window.location.origin && url.pathname.startsWith('/api/')) {
      const path = url.pathname.slice('/api'.length);
      const hit = findMockRoute(method, path);
      if (hit) {
        const res = await hit.route.handler(hit.match, url, init);
        return toResponse(res);
      }
    }
    return realFetch(input, init);
  };
}
