import { afterEach, describe, expect, it, vi } from 'vitest';

import { Client } from '../../api/client';
import { createBranch, deleteFile, putFile, utf8ToBase64 } from '../../api/contents';
import { branchNameProblem, defaultCommitMessage, defaultNewBranchName, fileNameProblem, lineDiff } from './edit-helpers';

describe('defaults', () => {
  it('commit message follows legacy', () => {
    expect(defaultCommitMessage({ isNewFile: true, fileName: 'a.md' })).toBe('Create a.md');
    expect(defaultCommitMessage({ isNewFile: false, fileName: 'a.md', oldPath: 'd/a.md', newPath: 'd/a.md' })).toBe('Update a.md');
    expect(defaultCommitMessage({ isNewFile: false, fileName: 'b.md', oldPath: 'a.md', newPath: 'b.md' })).toBe('Rename a.md to b.md');
  });
  it('new branch name skips taken patch branches', () => {
    expect(defaultNewBranchName('dev', ['main'])).toBe('dev-patch-1');
    expect(defaultNewBranchName('dev', ['dev-patch-1', 'dev-patch-2'])).toBe('dev-patch-3');
  });
});

describe('name checks', () => {
  it('file names', () => {
    expect(fileNameProblem('docs/a.md')).toBeNull();
    expect(fileNameProblem('')).not.toBeNull();
    expect(fileNameProblem('a//b')).not.toBeNull();
    expect(fileNameProblem('../x')).not.toBeNull();
    expect(fileNameProblem('.git/config')).not.toBeNull();
    expect(fileNameProblem(' a')).not.toBeNull();
  });
  it('branch names', () => {
    expect(branchNameProblem('dev-patch-1')).toBeNull();
    expect(branchNameProblem('feature/x')).toBeNull();
    expect(branchNameProblem('HEAD')).toBe('New branch name can not be "HEAD"');
    for (const bad of ['', 'a b', 'a..b', 'a~1', 'x.lock', '/a', 'a/', '-a', 'a@{1}']) expect(branchNameProblem(bad)).not.toBeNull();
  });
});

describe('lineDiff', () => {
  const kinds = (d: ReturnType<typeof lineDiff>) => d.map((l) => `${l.type === 'add' ? '+' : l.type === 'del' ? '-' : ' '}${l.text}`);
  it('marks changed lines, removals first', () => {
    expect(kinds(lineDiff('a\nb\nc\n', 'a\nB\nc\nd\n'))).toEqual([' a', '-b', '+B', ' c', '+d']);
  });
  it('numbers old and new lines', () => {
    const d = lineDiff('x\ny\n', 'w\nx\ny\n');
    expect(d[0]).toEqual({ type: 'add', text: 'w', oldNo: null, newNo: 1 });
    expect(d[2]).toEqual({ type: 'context', text: 'y', oldNo: 2, newNo: 3 });
  });
  it('handles empty sides and identical text', () => {
    expect(kinds(lineDiff('', 'a'))).toEqual(['+a']);
    expect(kinds(lineDiff('a\n', ''))).toEqual(['-a']);
    expect(lineDiff('a\nb', 'a\nb').every((l) => l.type === 'context')).toBe(true);
  });
  it('falls back to remove-all/add-all above the limit', () => {
    expect(kinds(lineDiff('a\nb', 'c\nd', 1))).toEqual(['-a', '-b', '+c', '+d']);
  });
});

describe('contents API', () => {
  afterEach(() => vi.unstubAllGlobals());
  const api = () => new Client({ base: '/api', getToken: () => 't' });
  const stub = (status = 200, body: unknown = { commit: { sha: 'c' }, content: null }) => {
    const calls: { url: string; init: RequestInit }[] = [];
    vi.stubGlobal('fetch', (url: string, init: RequestInit) => {
      calls.push({ url, init });
      return Promise.resolve(new Response(JSON.stringify(body), { status }));
    });
    return calls;
  };

  it('base64-encodes UTF-8', () => {
    expect(utf8ToBase64('héllo ✓')).toBe(Buffer.from('héllo ✓', 'utf8').toString('base64'));
  });

  it('PUTs file content with the blob sha and branch', async () => {
    const calls = stub();
    await putFile(api(), { owner: 'o', repo: 'r' }, { path: 'd/a b.md', content: 'x', message: 'm', branch: 'main', sha: 'abc' });
    expect(calls[0]?.url).toBe('/api/repos/o/r/contents/d/a%20b.md');
    expect(calls[0]?.init.method).toBe('PUT');
    expect(JSON.parse(String(calls[0]?.init.body))).toEqual({ message: 'm', content: 'eA==', branch: 'main', sha: 'abc' });
  });

  it('creates branches and deletes files', async () => {
    const calls = stub(201, { ref: 'refs/heads/x', object: { sha: 's', type: 'commit' } });
    await createBranch(api(), { owner: 'o', repo: 'r' }, 'x', 's');
    expect(JSON.parse(String(calls[0]?.init.body))).toEqual({ ref: 'refs/heads/x', sha: 's' });
    await deleteFile(api(), { owner: 'o', repo: 'r' }, { path: 'a', sha: 'b', message: 'm', branch: 'x' });
    expect(calls[1]?.init.method).toBe('DELETE');
  });

  it('surfaces the server message of a protection error', async () => {
    stub(409, { message: 'Changes must be made through a pull request.', errors: ['Required status check "ci" is expected.'] });
    await expect(putFile(api(), { owner: 'o', repo: 'r' }, { path: 'a', content: '', message: 'm', branch: 'main' })).rejects.toMatchObject({
      status: 409,
      message: 'Changes must be made through a pull request.: Required status check "ci" is expected.',
    });
  });
});
