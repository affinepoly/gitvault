/*
 * Imported from the legacy frontend: packages/ref-selector/use-refs.ts.
 * Changes: refs come from the caller (`RepoRefs`, loaded by src/repos/use-refs.ts) instead of
 * being fetched per ref type, so the status is always 'loaded', the imperative `Renderer`
 * bridge is replaced by `useMemo`.
 */
import { useMemo } from 'react';

import type { RepoRefs } from '../../repos/use-refs';
import { SearchIndex } from './search-index';

type RefsStatus = 'uninitialized' | 'loading' | 'loaded' | 'failed';

export interface RefsState {
  status: RefsStatus;
  refs: string[];
  showCreateAction: boolean;
}

/** Given the repository refs and filter parameters, returns the filtered list of refs. */
export function useRefs(repoRefs: RepoRefs, refType: 'branch' | 'tag', filterText: string, canCreate = false): RefsState {
  // One index for each ref type so that switching tabs reuses them.
  const branchIndex = useMemo(() => new SearchIndex('branch', repoRefs.branches.map((b) => b.name)), [repoRefs.branches]);
  const tagIndex = useMemo(() => new SearchIndex('tag', repoRefs.tags.map((t) => t.name)), [repoRefs.tags]);

  return useMemo((): RefsState => {
    const index = refType === 'branch' ? branchIndex : tagIndex;
    index.search(filterText);
    return { status: 'loaded', refs: index.currentSearchResult, showCreateAction: canCreate && index.searchTerm.length > 0 && !index.exactMatchFound };
  }, [branchIndex, tagIndex, refType, filterText, canCreate]);
}
