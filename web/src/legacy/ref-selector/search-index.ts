/*
 * Imported from the legacy frontend: packages/ref-selector/search-index.ts.
 * Changes: the index is filled from refs already loaded by the caller (`RepoRefs`), so the
 * fetch from the Rails refs endpoint, the localStorage cache (`cacheKey`), stats and the
 * `Renderer` callback are dropped. The search itself (exact match first, then prefix matches,
 * then other substring matches; case sensitive) is unchanged.
 */
export const RefType = {
  Branch: 'branch',
  Tag: 'tag',
} as const;

export type RefType = (typeof RefType)[keyof typeof RefType];

// Stores a list of refs for local search.
export class SearchIndex {
  refType: RefType;

  // The items we have in memory.
  knownItems: string[];

  // items in knownItems matching the current query
  currentSearchResult: string[];

  // does the current search match an item exactly?
  exactMatchFound = false;

  // The string currently being used to search
  searchTerm = '';

  constructor(refType: RefType, knownItems: string[]) {
    this.refType = refType;
    this.knownItems = knownItems;
    this.currentSearchResult = knownItems;
  }

  // Perform a substring search for the given query among all known items.
  // Prefix-matches should be sorted before other substring matches.
  search(query: string) {
    this.searchTerm = query;
    this.exactMatchFound = false;
    if (query === '') {
      this.currentSearchResult = this.knownItems;
      return;
    }
    const result: string[] = [];
    const prefixes: string[] = [];
    let pos;
    for (const ref of this.knownItems) {
      pos = ref.indexOf(query);
      if (pos < 0) continue;
      if (pos === 0) {
        if (query === ref) {
          // exact match first
          prefixes.unshift(ref);
          this.exactMatchFound = true;
        } else {
          // sort prefix matches before other matches
          prefixes.push(ref);
        }
        continue;
      }
      result.push(ref);
    }
    this.currentSearchResult = [...prefixes, ...result];
  }
}
