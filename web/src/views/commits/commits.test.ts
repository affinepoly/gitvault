import { expect, test } from 'vitest';
import { commitsHref, splitMessage } from './commit-helpers';

test('commit history links keep the other filters', () => {
  const p = new URLSearchParams('author=dev&page=3');
  expect(commitsHref('/o/r/commits/main', p, { page: '4' })).toBe('/o/r/commits/main?author=dev&page=4');
  expect(commitsHref('/o/r/commits/main', p, { author: null, page: null })).toBe('/o/r/commits/main');
});

test('commit message subject and body', () => {
  expect(splitMessage('Fix it\n\nBecause.\nMore.\n')).toEqual({ subject: 'Fix it', body: 'Because.\nMore.' });
  expect(splitMessage('One line')).toEqual({ subject: 'One line', body: '' });
});
