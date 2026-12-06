import { describe, expect, it } from 'vitest';

import { SearchIndex } from './search-index';

describe('SearchIndex', () => {
  const index = () => new SearchIndex('branch', ['feature/main-fix', 'main-2', 'dev', 'main']);

  it('returns every ref for an empty query', () => {
    const i = index();
    i.search('');
    expect(i.currentSearchResult).toEqual(['feature/main-fix', 'main-2', 'dev', 'main']);
    expect(i.exactMatchFound).toBe(false);
  });

  it('puts the exact match first, then prefix matches, then other matches', () => {
    const i = index();
    i.search('main');
    expect(i.currentSearchResult).toEqual(['main', 'main-2', 'feature/main-fix']);
    expect(i.exactMatchFound).toBe(true);
  });

  it('is case sensitive', () => {
    const i = index();
    i.search('MAIN');
    expect(i.currentSearchResult).toEqual([]);
  });
});
