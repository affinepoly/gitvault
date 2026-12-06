import { test } from 'vitest';
import assert from 'node:assert/strict';
import { legacyHashPath, loginPath, routablePath, safeReturnTo } from './navigation';

const here = { origin: 'http://h:1', pathname: '/dev/hello/pull/3', search: '' };

test('old hash bookmarks become paths', () => {
  assert.equal(legacyHashPath('#/dev/hello/issues?q=x'), '/dev/hello/issues?q=x');
  assert.equal(legacyHashPath('#issuecomment-1'), null);
  assert.equal(legacyHashPath(''), null);
});

test('same-origin app links are routed, others left to the browser', () => {
  assert.equal(routablePath('/dev/hello/issues/1', here), '/dev/hello/issues/1');
  assert.equal(routablePath('http://h:1/dev/hello/pull/3/files#diff-a', here), '/dev/hello/pull/3/files#diff-a');
  assert.equal(routablePath('files', here), '/dev/hello/pull/files');
  assert.equal(routablePath('#/dev/hello', here), '/dev/hello');
  assert.equal(routablePath('#issuecomment-5', here), null);
  assert.equal(routablePath('https://example.com/x', here), null);
  assert.equal(routablePath('/api/repos/dev/hello/zipball', here), null);
  assert.equal(routablePath('/avatars/u/1', here), null);
  assert.equal(routablePath('mailto:a@b.c', here), null);
});

test('login keeps the return path, and only accepts app paths', () => {
  assert.equal(loginPath(), '/login');
  assert.equal(loginPath('/dev/hello/pull/3?x=1'), '/login?return_to=%2Fdev%2Fhello%2Fpull%2F3%3Fx%3D1');
  assert.equal(safeReturnTo('?return_to=%2Fdev%2Fhello'), '/dev/hello');
  assert.equal(safeReturnTo('?return_to=%2F%2Fevil.com'), '/');
  assert.equal(safeReturnTo('?return_to=https%3A%2F%2Fevil.com'), '/');
  assert.equal(safeReturnTo(''), '/');
});
