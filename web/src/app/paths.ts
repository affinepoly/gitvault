/**
 * Route builders for the hash URL scheme kept from the pre-React app:
 * `#/repo/{id}/{tab}?ref=&path=&base=&head=`. They return router paths
 * (without the `#`); use them with react-router's `<Link to>` / `navigate`.
 * Local stand-in for the legacy `@gitvault-ui/paths` package.
 */
export type Tab = 'code' | 'branches' | 'refs' | 'compare' | 'releases';

export function repoPath(id: string, tab: Tab, params: Record<string, string | undefined> = {}): string {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v) q.set(k, v);
  const s = q.toString();
  return `/repo/${encodeURIComponent(id)}/${tab}${s ? `?${s}` : ''}`;
}

/** Legacy `repositoryTreePath` equivalent: a directory or file at a ref. */
export const repositoryTreePath = ({ repoId, commitish, path }: { repoId: string; commitish: string; path?: string }) =>
  repoPath(repoId, 'code', { ref: commitish, path: path || undefined });
