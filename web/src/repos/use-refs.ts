import type { Client, ShortBranch } from '../api';
import type { RepoLoc } from '../app/paths';

/** Branches and tags of a repository (legacy ref-selector `use-refs`), from `branches` and `git/matching-refs/tags`. */
export interface RepoRefs {
  branches: ShortBranch[];
  tags: { name: string; sha: string }[];
}

const cache = new Map<string, Promise<RepoRefs>>();

/** Cached per repository for the session; `refresh` drops the cache entry first. */
export function loadRefs(api: Client, loc: RepoLoc, refresh = false): Promise<RepoRefs> {
  const key = `${loc.owner}/${loc.repo}`;
  if (refresh) cache.delete(key);
  let p = cache.get(key);
  if (!p) {
    p = Promise.all([
      api.branches(loc),
      api.refs(loc, 'tags').catch(() => []),
    ]).then(([branches, tagRefs]) => ({
      branches,
      tags: tagRefs.map((r) => ({ name: r.ref.replace(/^refs\/tags\//, ''), sha: r.object.sha })),
    }));
    p.catch(() => cache.delete(key));
    cache.set(key, p);
  }
  return p;
}

export const refNames = (r: RepoRefs): string[] => [...r.branches.map((b) => b.name), ...r.tags.map((t) => t.name)];
