import { expect, test } from 'vitest';

import { httpUrl, websiteUrl } from './safe-url';

test('httpUrl keeps http(s) URLs only', () => {
  expect(httpUrl('https://example.com/a?b')).toBe('https://example.com/a?b');
  expect(httpUrl(' HTTP://example.com ')).toBe('http://example.com/');
  for (const bad of ['javascript:alert(1)', ' javascript:alert(1)', 'JaVaScRiPt:alert(1)', 'data:text/html,x', 'vbscript:x', 'example.com', '//evil.example', 'https://', '', null, undefined, 42 as unknown as string]) {
    expect(httpUrl(bad)).toBeNull();
  }
});

test('websiteUrl adds https:// to bare hosts and refuses other schemes', () => {
  expect(websiteUrl('example.com/me')).toBe('https://example.com/me');
  expect(websiteUrl('http://example.com')).toBe('http://example.com/');
  for (const bad of ['javascript:alert(1)', 'mailto:a@b', '/relative', '//evil.example', '\\\\x', '  ', 'java\nscript:alert(1)']) {
    expect(websiteUrl(bad), bad).toBeNull();
  }
});
