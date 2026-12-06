/**
 * Browser-history routing helpers: the app uses real paths (`/dev/hello/pull/3`), the same as the
 * legacy web routes, so the server's `html_url` values open the right page directly.
 */

/** Path prefixes that are served by the backend or as files, never by the router. */
const SERVER_PREFIXES = ['/api/', '/avatars/', '/assets/'];

/**
 * Old hash-routed bookmarks (`/#/dev/hello/issues`): the path in the hash, or null. This shim is
 * the only remaining use of the hash for routing; in-page fragments (`#issuecomment-1`) stay.
 */
export function legacyHashPath(hash: string): string | null {
  return hash.startsWith('#/') ? hash.slice(1) : null;
}

/** Rewrite an old `#/…` URL in place (before the router reads the location). */
export function upgradeLegacyHashUrl(loc: Location = window.location, history: History = window.history): void {
  const path = legacyHashPath(loc.hash);
  if (path !== null) history.replaceState(history.state, '', path);
}

/**
 * The router path for a same-origin anchor href that the app should navigate to without a page
 * load, or null when the browser should handle it (other origin, server paths, fragment-only links
 * on the current page).
 */
export function routablePath(href: string, current: { origin: string; pathname: string; search: string }): string | null {
  let url: URL;
  try {
    url = new URL(href, `${current.origin}${current.pathname}${current.search}`);
  } catch {
    return null;
  }
  if (url.origin !== current.origin) return null;
  if (SERVER_PREFIXES.some((p) => url.pathname.startsWith(p))) return null;
  const legacy = legacyHashPath(url.hash);
  if (legacy !== null) return legacy;
  // Fragment-only change on the same page: native scrolling to the anchor.
  if (url.pathname === current.pathname && url.search === current.search && url.hash) return null;
  return `${url.pathname}${url.search}${url.hash}`;
}

/** Whether a click on an anchor is a plain primary click (no new tab, download or target). */
export function isPlainClick(e: MouseEvent, a: HTMLAnchorElement): boolean {
  if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return false;
  if (a.hasAttribute('download')) return false;
  const target = a.getAttribute('target');
  if (target && target !== '_self') return false;
  return !/\bexternal\b/.test(a.getAttribute('rel') ?? '');
}

/** Legacy sign-in path, with the page to return to afterwards. */
export function loginPath(returnTo?: string): string {
  if (!returnTo || returnTo === '/' || returnTo.startsWith('/login')) return '/login';
  return `/login?return_to=${encodeURIComponent(returnTo)}`;
}

/** The `return_to` of a sign-in URL, only when it is an app path (no open redirect). */
export function safeReturnTo(search: string): string {
  const v = new URLSearchParams(search).get('return_to') ?? '';
  return v.startsWith('/') && !v.startsWith('//') && !v.startsWith('/\\') && !v.startsWith('/login') ? v : '/';
}

/**
 * True when a route path has a `.` or `..` segment once percent-decoded (`/%2e%2e/x`). The router
 * would hand `..` to the pages as a param and the API path builders refuse it; such routes render
 * the not-found page instead.
 */
export function hasDotSegment(pathname: string): boolean {
  return pathname.split('/').some((seg) => {
    let s = seg;
    try {
      s = decodeURIComponent(seg);
    } catch {
      return false;
    }
    return s === '.' || s === '..';
  });
}
