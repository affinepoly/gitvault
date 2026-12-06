import { afterEach, expect, test, vi } from 'vitest';

import { copyText } from './copy';

/** A minimal document with a body and execCommand for the textarea fallback. */
function fakeDocument(execResult: boolean | 'throw') {
  const appended: { value: string }[] = [];
  const doc = {
    activeElement: null,
    body: {
      appendChild: (n: { value: string }) => appended.push(n),
      removeChild: () => undefined,
    },
    createElement: () => ({ value: '', style: {}, setAttribute: () => undefined, select: () => undefined }),
    execCommand: vi.fn(() => {
      if (execResult === 'throw') throw new Error('nope');
      return execResult;
    }),
  };
  vi.stubGlobal('document', doc);
  return { doc, appended };
}

afterEach(() => vi.unstubAllGlobals());

test('uses navigator.clipboard when it works', async () => {
  const writeText = vi.fn(async () => undefined);
  vi.stubGlobal('navigator', { clipboard: { writeText } });
  const { doc } = fakeDocument(true);
  expect(await copyText('a')).toBe(true);
  expect(writeText).toHaveBeenCalledWith('a');
  expect(doc.execCommand).not.toHaveBeenCalled();
});

test('falls back to execCommand when the clipboard API rejects', async () => {
  vi.stubGlobal('navigator', { clipboard: { writeText: () => Promise.reject(new DOMException('denied', 'NotAllowedError')) } });
  const { doc, appended } = fakeDocument(true);
  expect(await copyText('b')).toBe(true);
  expect(doc.execCommand).toHaveBeenCalledWith('copy');
  expect(appended[0]?.value).toBe('b');
});

test('falls back on plain http (no navigator.clipboard) and never rejects', async () => {
  vi.stubGlobal('navigator', {});
  fakeDocument(false);
  expect(await copyText('c')).toBe(false);
  fakeDocument('throw');
  expect(await copyText('d')).toBe(false);
});
