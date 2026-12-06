/**
 * Route builders for the public URL scheme (browser paths, the same as the legacy web routes):
 *
 *   /{owner}/{repo}                         repository overview (code)
 *   /{owner}/{repo}/tree/{ref}/{path}       directory
 *   /{owner}/{repo}/blob/{ref}/{path}       file
 *   /{owner}/{repo}/branches[/{view}]       branches (view: yours | active | stale | all)
 *   /{owner}/{repo}/refs                    refs
 *   /{owner}/{repo}/compare[/{base}...{head}]
 *   /{owner}/{repo}/releases
 *   /{owner}/{repo}/{tab}                   other repository tabs (issues, pulls, ...)
 *
 * Old `#/repo/{id}/{tab}?ref=&path=&base=&head=` links are redirected (see LegacyRepoRedirect).
 * Local stand-in for the legacy `@gitvault-ui/paths` package.
 */
export interface RepoLoc {
  owner: string;
  repo: string;
}

const seg = encodeURIComponent;
/** Encode each segment of a ref or path, keeping the slashes. */
export const segs = (p: string): string => p.split('/').map(seg).join('/');

export const repoPath = (r: RepoLoc): string => `/${seg(r.owner)}/${seg(r.repo)}`;
export const ownerPath = (owner: string): string => `/${seg(owner)}`;

export const treePath = (r: RepoLoc, ref: string, path = ''): string =>
  `${repoPath(r)}/tree/${segs(ref)}${path ? `/${segs(path)}` : ''}`;
export const blobPath = (r: RepoLoc, ref: string, path: string): string => `${repoPath(r)}/blob/${segs(ref)}/${segs(path)}`;
export const branchesPath = (r: RepoLoc, view?: string): string => `${repoPath(r)}/branches${view ? `/${seg(view)}` : ''}`;
export const refsPath = (r: RepoLoc): string => `${repoPath(r)}/refs`;
export const releasesPath = (r: RepoLoc): string => `${repoPath(r)}/releases`;
/** One release (legacy `/releases/tag/{tag}`). */
export const releaseTagPath = (r: RepoLoc, tag: string): string => `${repoPath(r)}/releases/tag/${segs(tag)}`;
export const commitsPath = (r: RepoLoc, ref: string, path = ''): string =>
  `${repoPath(r)}/commits/${segs(ref)}${path ? `/${segs(path)}` : ''}`;
export const commitPath = (r: RepoLoc, sha: string): string => `${repoPath(r)}/commit/${seg(sha)}`;
export const comparePath = (r: RepoLoc, base?: string, head?: string): string =>
  base && head ? `${repoPath(r)}/compare/${segs(base)}...${segs(head)}` : `${repoPath(r)}/compare`;
export const repoTabPath = (r: RepoLoc, tab: string): string => `${repoPath(r)}/${seg(tab)}`;

/** Legacy `repositoryTreePath`: a directory or file at a ref. */
export const repositoryTreePath = ({ repo, commitish, path, action = 'tree' }: { repo: RepoLoc; commitish: string; path?: string; action?: 'tree' | 'blob' }) =>
  action === 'blob' && path ? blobPath(repo, commitish, path) : treePath(repo, commitish, path);

/**
 * Split the part after `tree/` or `blob/` into a ref and a path. Ref names may contain slashes,
 * so the longest known ref that prefixes the splat wins; otherwise the first segment is the ref.
 */
export function splitRefPath(splat: string, knownRefs: readonly string[]): { ref: string; path: string } {
  const clean = splat.replace(/^\/+|\/+$/g, '');
  let best = '';
  for (const r of knownRefs) {
    if ((clean === r || clean.startsWith(`${r}/`)) && r.length > best.length) best = r;
  }
  const ref = best || (clean.split('/')[0] ?? '');
  return { ref, path: clean.slice(ref.length).replace(/^\/+/, '') };
}

/** Parse `base...head` (also `base..head`, or only `head`) from a compare URL. */
export function parseCompareSpec(spec: string | undefined): { base?: string; head?: string } {
  if (!spec) return {};
  const i = spec.indexOf('...');
  if (i >= 0) return { base: spec.slice(0, i) || undefined, head: spec.slice(i + 3) || undefined };
  const j = spec.indexOf('..');
  if (j >= 0) return { base: spec.slice(0, j) || undefined, head: spec.slice(j + 2) || undefined };
  return { head: spec };
}

/** Map an old `/repo/{id}/{tab}?…` link (tab and query) to the public path. */
export function legacyToPublic(r: RepoLoc, tab: string | undefined, q: URLSearchParams, defaultBranch: string): string {
  switch (tab) {
    case 'branches':
      return branchesPath(r);
    case 'refs':
      return refsPath(r);
    case 'releases':
      return releasesPath(r);
    case 'compare':
      return comparePath(r, q.get('base') || defaultBranch, q.get('head') || undefined);
    default: {
      const ref = q.get('ref');
      const path = q.get('path');
      if (path) return treePath(r, ref || defaultBranch, path);
      return ref ? treePath(r, ref) : repoPath(r);
    }
  }
}
