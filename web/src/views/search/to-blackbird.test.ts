import { describe, expect, test } from 'vitest';

import { highlightSegments } from '../../legacy/blackbird-search/components/search-result/SearchMatchText';
import { highlight, queryWords } from './to-blackbird';

describe('search highlights', () => {
  test('query words drop qualifiers', () => {
    expect(queryWords('parser language:Rust "incremental" is:open')).toEqual(['parser', 'incremental']);
  });

  test('highlight escapes text and marks matches', () => {
    expect(highlight('a <b> parser & co', ['parser'])).toBe('a &lt;b&gt; <em>parser</em> &amp; co');
  });

  test('segments keep whitespace and decode entities', () => {
    expect(highlightSegments('Fork of <em>parser</em> with &lt;tags&gt; &amp; &#39;quotes&#39;')).toEqual([
      { text: 'Fork of ', match: false },
      { text: 'parser', match: true },
      { text: " with <tags> & 'quotes'", match: false },
    ]);
  });
});
