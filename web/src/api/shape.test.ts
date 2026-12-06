// Malformed API responses (UI fuzzer finding 10): readers, body check, label colours.
import { expect, test } from 'vitest';

import { ApiError, Client, parseResource, type FetchLike } from './client';
import { request } from './http';
import { arr, num, str, validCommits } from './shape';
import { safeHexColor } from '../legacy/label-token/color';

test('arr / str / num fall back on null, missing and wrong types', () => {
  expect(arr([1])).toEqual([1]);
  expect(arr(null)).toEqual([]);
  expect(arr('a,b' as unknown)).toEqual([]);
  expect(str(5)).toBe('');
  expect(str(null, 'x')).toBe('x');
  expect(num('3')).toBe(0);
  expect(num(Number.NaN, 1)).toBe(1);
  expect(num(7)).toBe(7);
});

test('validCommits drops entries without a usable commit part', () => {
  const ok = { sha: 'a', commit: { message: 'm', author: { name: 'n' }, committer: { date: 'd' } } };
  const list = [ok, null, { sha: 'b', commit: null }, { sha: 'c', commit: { message: 1, author: {}, committer: {} } }, { sha: 'd', commit: { message: 'm', author: null, committer: {} } }];
  expect(validCommits(list as (typeof ok | null)[])).toEqual([ok]);
  expect(validCommits(null)).toEqual([]);
});

test('a GET body that is null, a scalar or empty is a malformed response', async () => {
  expect(parseResource(200, '{"a":1}')).toEqual({ a: 1 });
  expect(parseResource(200, '[]')).toEqual([]);
  for (const bad of ['null', '"x"', '3', 'true']) expect(() => parseResource(200, bad)).toThrow(ApiError);
  expect(() => parseResource(200, '')).toThrow(ApiError);
  const body = (text: string): FetchLike => async () => new Response(text, { status: 200 });
  await expect(new Client({ fetch: body('null') }).get('/repos/a/b')).rejects.toThrow(ApiError);
  await expect(request(new Client({ fetch: body('') }), 'GET', '/notifications')).rejects.toThrow(ApiError);
  // Writes may answer with an empty body.
  await expect(request(new Client({ fetch: body('') }), 'PUT', '/x')).resolves.toMatchObject({ data: undefined });
});

test('label colours that are not hex fall back to grey', () => {
  expect(safeHexColor('#d73a4a')).toBe('#d73a4a');
  expect(safeHexColor('d73a4a')).toBe('#d73a4a');
  expect(safeHexColor('fff')).toBe('#fff');
  for (const bad of ['#d73a4aWWWW', 'd7<img src=x>', '', null, 5, 'red']) expect(safeHexColor(bad)).toBe('#999999');
});
