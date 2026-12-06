import { test } from 'vitest';
import assert from 'node:assert/strict';
import { blobPath, comparePath, legacyToPublic, parseCompareSpec, splitRefPath, treePath } from './paths';

const R = { owner: 'dev', repo: 'hello' };

test('builders encode segments and keep slashes', () => {
  assert.equal(treePath(R, 'feature/x', 'src/a b.ts'), '/dev/hello/tree/feature/x/src/a%20b.ts');
  assert.equal(treePath(R, 'main'), '/dev/hello/tree/main');
  assert.equal(blobPath(R, 'main', 'README.md'), '/dev/hello/blob/main/README.md');
  assert.equal(comparePath(R, 'main', 'feature/x'), '/dev/hello/compare/main...feature/x');
  assert.equal(comparePath(R), '/dev/hello/compare');
});

test('splitRefPath prefers the longest known ref', () => {
  const refs = ['main', 'feature', 'feature/x'];
  assert.deepEqual(splitRefPath('feature/x/src/a.ts', refs), { ref: 'feature/x', path: 'src/a.ts' });
  assert.deepEqual(splitRefPath('main', refs), { ref: 'main', path: '' });
  assert.deepEqual(splitRefPath('abc123/dir/', refs), { ref: 'abc123', path: 'dir' });
  assert.deepEqual(splitRefPath('mainline/x', refs), { ref: 'mainline', path: 'x' });
});

test('parseCompareSpec handles three and two dots', () => {
  assert.deepEqual(parseCompareSpec('main...feature/x'), { base: 'main', head: 'feature/x' });
  assert.deepEqual(parseCompareSpec('a..b'), { base: 'a', head: 'b' });
  assert.deepEqual(parseCompareSpec('topic'), { head: 'topic' });
  assert.deepEqual(parseCompareSpec(undefined), {});
});

test('old #/repo/{id} links map to public paths', () => {
  const q = (s: string) => new URLSearchParams(s);
  assert.equal(legacyToPublic(R, undefined, q(''), 'main'), '/dev/hello');
  assert.equal(legacyToPublic(R, 'code', q('ref=dev&path=src/x'), 'main'), '/dev/hello/tree/dev/src/x');
  assert.equal(legacyToPublic(R, 'code', q('path=README.md'), 'main'), '/dev/hello/tree/main/README.md');
  assert.equal(legacyToPublic(R, 'compare', q('base=main&head=f'), 'main'), '/dev/hello/compare/main...f');
  assert.equal(legacyToPublic(R, 'branches', q(''), 'main'), '/dev/hello/branches');
});
