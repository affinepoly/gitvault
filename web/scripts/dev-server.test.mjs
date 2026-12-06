// Runs the doctests of dev_server.py (SPA fallback, origin rewriting) under `npm test`.
// Skipped when python3 is not installed.
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

const web = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const hasPython = spawnSync('python3', ['--version']).status === 0;

test.skipIf(!hasPython)('dev_server.py doctests pass', () => {
  const r = spawnSync('python3', ['-I', '-m', 'doctest', path.join(web, 'dev_server.py')], { encoding: 'utf8' });
  expect(r.stdout + r.stderr).toBe('');
  expect(r.status).toBe(0);
});
