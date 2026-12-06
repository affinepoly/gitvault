import { test } from 'vitest';
import assert from 'node:assert/strict';
import { toDirectoryItems } from './loaders/fetch-tree';
import { filterPaths, matchPositions } from './find-file';

test('matchPositions prefers a contiguous match, else matches in order', () => {
  assert.deepEqual(matchPositions('read', 'docs/README.md'), [5, 6, 7, 8]);
  assert.deepEqual(matchPositions('dr', 'docs/README.md'), [0, 5]);
  assert.equal(matchPositions('xyz', 'docs/README.md'), null);
  assert.deepEqual(matchPositions('', 'a'), []);
});

test('filterPaths keeps matches and ranks file-name hits first', () => {
  const list = ['src/main.rs', 'docs/maintainers.md', 'README.md', 'lib/domain/x.rs'];
  const out = filterPaths(list, 'main');
  assert.deepEqual(out.slice(0, 2), ['src/main.rs', 'docs/maintainers.md']);
  assert.ok(!out.includes('README.md'));
});

test('toDirectoryItems maps git tree entries, directories first', () => {
  const items = toDirectoryItems(
    [
      { path: 'b.txt', mode: '100644', type: 'blob', sha: '1' },
      { path: 'link', mode: '120000', type: 'blob', sha: '2' },
      { path: 'src', mode: '040000', type: 'tree', sha: '3' },
      { path: 'vendor', mode: '160000', type: 'commit', sha: '4' },
    ],
    'pkg',
  );
  assert.deepEqual(
    items.map((i) => [i.path, i.contentType]),
    [
      ['pkg/src', 'directory'],
      ['pkg/b.txt', 'file'],
      ['pkg/link', 'symlink_file'],
      ['pkg/vendor', 'submodule'],
    ],
  );
});
