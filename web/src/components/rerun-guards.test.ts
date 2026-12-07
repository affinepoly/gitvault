// Guards added after the UI fuzzer rerun: relative-time inputs and image sources from the API.
import { expect, test } from 'vitest';

import { isValidDateInput } from './relative-time-input';
import { imageSrc } from './safe-url';
import { hasOwner } from '../api/shape';

test('RelativeTime shows only valid dates', () => {
  expect(isValidDateInput('2026-01-02T03:04:05Z', undefined)).toBe(true);
  expect(isValidDateInput(undefined, new Date(0))).toBe(true);
  expect(isValidDateInput(undefined, undefined)).toBe(true);
  expect(isValidDateInput('2026-01-02WWWWWWWW', undefined)).toBe(false);
  expect(isValidDateInput(42, undefined)).toBe(false);
  expect(isValidDateInput(undefined, new Date('x'))).toBe(false);
  expect(isValidDateInput(undefined, '2026-01-01')).toBe(false);
});

test('image sources: http(s), same-origin paths and inline images only', () => {
  expect(imageSrc('https://a.example/u.png')).toBe('https://a.example/u.png');
  expect(imageSrc('/avatars/u/1')).toBe('/avatars/u/1');
  expect(imageSrc('data:image/svg+xml;base64,AA')).toBe('data:image/svg+xml;base64,AA');
  for (const bad of ['javascript:window.x=1', 'data:text/html,x', '//evil.example/x', '', null, undefined]) expect(imageSrc(bad)).toBe('');
});

test('hasOwner needs a string owner login', () => {
  expect(hasOwner({ owner: { login: 'dev' } })).toBe(true);
  expect(hasOwner({ owner: null })).toBe(false);
  expect(hasOwner({ owner: { login: 5 } })).toBe(false);
  expect(hasOwner(null)).toBe(false);
});
