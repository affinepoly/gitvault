import { test } from 'vitest';
import assert from 'node:assert/strict';
import { caughtState, resetState } from './error-state';

test('error boundary keeps the error and clears it when the route changes', () => {
  const caught = caughtState('boom');
  assert.ok(caught.error instanceof Error);
  assert.equal(caught.error?.message, 'boom');
  const state = { error: new Error('x'), key: '/a' };
  assert.equal(resetState('/a', state), null);
  assert.deepEqual(resetState('/b', state), { error: null, key: '/b' });
});
