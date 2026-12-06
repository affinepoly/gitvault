import { expect, test } from 'vitest';
import { issueCountQuery } from './list-filters';

test('issue tab counts search is:issue only, keeping the filters', () => {
  expect(issueCountQuery('is:issue is:open label:bug author:dev', 'dev', 'hello', 'closed')).toBe('repo:dev/hello is:issue is:closed label:bug author:dev');
  expect(issueCountQuery('is:open  sort:created-desc', 'o', 'r', 'open')).toBe('repo:o/r is:issue is:open');
});
