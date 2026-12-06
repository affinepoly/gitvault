import { describe, expect, test } from 'vitest';
import { autolinkUrl, exampleKey, exampleUrl, previewable, validateAutolink } from './autolink';

const ok = { key_prefix: 'TICKET-', url_template: 'https://example.com/TICKET?query=<num>', is_alphanumeric: true };

describe('autolink preview', () => {
  test('example key and url', () => {
    expect(exampleKey(ok)).toBe('TICKET-1a23v');
    expect(exampleUrl(ok)).toBe('https://example.com/TICKET?query=1a23v');
    expect(exampleKey({ ...ok, is_alphanumeric: false })).toBe('TICKET-123');
    expect(exampleUrl({ ...ok, is_alphanumeric: false })).toBe('https://example.com/TICKET?query=123');
  });

  test('only the first <num> is replaced (Ruby String#sub)', () => {
    expect(autolinkUrl('https://x.test/<num>/<num>', '7')).toBe('https://x.test/7/<num>');
  });
});

describe('autolink validation', () => {
  test('valid', () => {
    expect(validateAutolink(ok)).toEqual({});
    expect(previewable(ok)).toBe(true);
  });

  test('prefix rules', () => {
    expect(validateAutolink({ ...ok, key_prefix: '' }).key_prefix).toMatch(/blank/);
    expect(validateAutolink({ ...ok, key_prefix: '1ABC' }).key_prefix).toMatch(/begin with a letter/);
    expect(validateAutolink({ ...ok, key_prefix: 'ABC1' }).key_prefix).toMatch(/end with a number/);
    expect(validateAutolink({ ...ok, key_prefix: 'AB C-' }).key_prefix).toMatch(/only contain/);
    expect(validateAutolink({ ...ok, key_prefix: 'A'.repeat(33) }).key_prefix).toMatch(/too long/);
    expect(validateAutolink(ok, ['ticket-']).key_prefix).toMatch(/taken/);
    expect(validateAutolink({ ...ok, key_prefix: 'TICK' }, ['TICKET-']).base).toMatch(/existing prefix "TICKET-" starts with the new prefix/);
    expect(validateAutolink({ ...ok, key_prefix: 'TICKET-PR-' }, ['TICKET-']).base).toMatch(/new prefix starts with the existing prefix/);
  });

  test('url rules', () => {
    expect(validateAutolink({ ...ok, url_template: '' }).url_template).toMatch(/blank/);
    expect(validateAutolink({ ...ok, url_template: 'https://x.test/ <num>' }).url_template).toMatch(/white space/);
    expect(validateAutolink({ ...ok, url_template: 'https://x.test/"<num>' }).url_template).toMatch(/quotes/);
    expect(validateAutolink({ ...ok, url_template: '/relative/<num>' }).url_template).toMatch(/absolute/);
    expect(validateAutolink({ ...ok, url_template: 'ftp://x.test/<num>' }).url_template).toMatch(/http\(s\)/);
    expect(validateAutolink({ ...ok, url_template: 'https://x.test/' }).url_template).toMatch(/<num> token/);
    expect(previewable({ ...ok, url_template: 'https://x.test/' })).toBe(false);
  });
});
