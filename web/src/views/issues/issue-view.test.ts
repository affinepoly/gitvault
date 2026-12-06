// Issue view logic (Vitest): timeline rollups and dividers, participants, composer formatting,
// state labels, mock routes. Run: npm test
import { test } from 'vitest';
import assert from 'node:assert/strict';
import type { Issue, SimpleUser, TimelineItem } from '../../api/issues';
import { ISSUES, USERS, makeComment, makeEvent } from '../../api/mocks/fixtures';
import { issueMockRoutes } from '../../api/mocks/issues';
import { applyFormat } from '../../legacy/comment-box/format';
import { getQuotedText } from '../../legacy/commenting/quote';
import { IssueStateChangeQuery, toStateReasonEnum } from '../../legacy/issue-pr-state/use-issue-pr-state';
import { milestoneProgress } from '../../legacy/issue-metadata/milestone-progress';
import { linkReferences } from '../../legacy/markdown-viewer/MarkdownViewer';
import { getLockString } from '../../legacy/timeline-items/utils/get-lock-string';
import { buildEntries, participantsOf, shouldAddDivider } from './timeline-entries';

const alice = USERS.alice;
const bob = USERS.bart;
const comment = (u: SimpleUser, hours: number, id: number): TimelineItem => ({ ...makeComment(42, id, u, hours, 'x'), event: 'commented', actor: u });

test('consecutive label and assignee changes by one actor roll up', () => {
  const items: TimelineItem[] = [
    makeEvent('labeled', alice, 10, { label: { name: 'bug', color: 'd73a4a' } }),
    makeEvent('labeled', alice, 10, { label: { name: 'api', color: '0075ca' } }),
    makeEvent('unlabeled', alice, 10, { label: { name: 'web', color: 'fbca04' } }),
    makeEvent('labeled', bob, 10, { label: { name: 'x', color: '000000' } }),
    makeEvent('assigned', bob, 9, { assignee: bob }),
    makeEvent('assigned', bob, 9, { assignee: alice }),
    comment(alice, 8, 1),
    makeEvent('closed', alice, 7, { state_reason: 'completed' }),
  ];
  const entries = buildEntries(items);
  assert.deepEqual(entries.map((e) => e.kind), ['labels', 'labels', 'assignees', 'comment', 'event']);
  const first = entries[0]!;
  assert.ok(first.kind === 'labels');
  assert.deepEqual(first.added.map((l) => l.name), ['bug', 'api']);
  assert.deepEqual(first.removed.map((l) => l.name), ['web']);
  const assigns = entries[2]!;
  assert.ok(assigns.kind === 'assignees' && assigns.added.length === 2);
});

test('events far apart in time are not rolled up', () => {
  const entries = buildEntries([
    makeEvent('labeled', alice, 30, { label: { name: 'a', color: '000000' } }),
    makeEvent('labeled', alice, 1, { label: { name: 'b', color: '000000' } }),
  ]);
  assert.equal(entries.length, 2);
});

test('dividers follow legacy shouldAddDivider', () => {
  const entries = buildEntries([
    comment(alice, 10, 1),
    makeEvent('labeled', alice, 9, { label: { name: 'a', color: '000000' } }),
    makeEvent('renamed', alice, 8, { rename: { from: 'a', to: 'b' } }),
    makeEvent('closed', alice, 7, { state_reason: 'completed' }),
    makeEvent('reopened', alice, 6),
    comment(bob, 5, 2),
  ]);
  assert.deepEqual(
    entries.map((_, i) => shouldAddDivider(entries, i)),
    [true, true, false, true, false, true],
  );
});

test('participants are unique, author first', () => {
  const issue = { user: bob } as Issue;
  const people = participantsOf(issue, [comment(alice, 2, 1), makeEvent('labeled', bob, 1, { label: { name: 'a', color: '000000' } }), comment(alice, 1, 2)]);
  assert.deepEqual(people.map((p) => p.login), ['bkowalski', 'alice-chen']);
});

test('toolbar formatting matches markdown-toolbar-element styles', () => {
  assert.deepEqual(applyFormat('make bold', 5, 9, 'bold'), { text: 'make **bold**', selectionStart: 7, selectionEnd: 11 });
  assert.equal(applyFormat('make **bold**', 7, 11, 'bold').text, 'make bold');
  assert.equal(applyFormat('a\nb', 0, 3, 'unordered-list').text, '- a\n- b');
  assert.equal(applyFormat('a\nb', 0, 3, 'ordered-list').text, '1. a\n2. b');
  assert.equal(applyFormat('x', 0, 1, 'task-list').text, '- [ ] x');
  assert.equal(applyFormat('title', 0, 0, 'heading').text, '### title');
  assert.equal(applyFormat('a\nb', 0, 3, 'code').text, '```\na\nb\n```');
  assert.equal(applyFormat('see', 0, 3, 'link').text, '[see](url)');
  assert.equal(applyFormat('', 0, 0, 'mention').text, '@');
});

test('quote reply and helpers', () => {
  assert.equal(getQuotedText('a\nb'), '> a\n> b\n');
  assert.equal(toStateReasonEnum('not_planned'), 'NOT_PLANNED');
  assert.equal(toStateReasonEnum(null), null);
  assert.equal(toStateReasonEnum('weird'), null);
  assert.match(IssueStateChangeQuery.COMPLETED, /reason:completed/);
  assert.equal(getLockString('too heated'), 'too heated');
  assert.equal(getLockString('off-topic'), 'off topic');
  assert.equal(milestoneProgress({ open_issues: 1, closed_issues: 3 }), 75);
  assert.equal(milestoneProgress({ open_issues: 0, closed_issues: 0 }), 0);
});

test('#n references and @mentions become links', () => {
  const out = linkReferences('see #12, ask @alice-chen. not a#3', (n) => `#/o/r/issues/${n}`, (l) => `#/${l}`);
  const links = out.filter((x) => typeof x !== 'string') as Array<{ props: { href: string } }>;
  assert.deepEqual(links.map((l) => l.props.href), ['#/o/r/issues/12', '#/alice-chen']);
});

const route = (method: string, path: string) => {
  for (const r of issueMockRoutes) {
    const m = r.method === method ? path.match(r.path) : null;
    if (m) return { r, m };
  }
  throw new Error(`no mock for ${method} ${path}`);
};

test('mock PATCH records timeline events like the backend', async () => {
  const n = ISSUES.find((i) => i.state === 'open' && i.labels.length === 0)?.number ?? 40;
  const call = async (method: string, path: string, body?: unknown) => {
    const { r, m } = route(method, path);
    const url = new URL(`http://x/api${path}`);
    return r.handler(m, url, body === undefined ? undefined : { method, body: JSON.stringify(body) });
  };
  await call('PATCH', `/repos/affinepoly/gitvault/issues/${n}`, { labels: ['bug'], state: 'closed', state_reason: 'not_planned' });
  const res = await call('GET', `/repos/affinepoly/gitvault/issues/${n}/timeline`);
  const events = (res.body as TimelineItem[]).slice(-5).map((e) => e.event);
  assert.ok(events.includes('closed') && events.includes('labeled'), events.join());
  const issue = (await call('GET', `/repos/affinepoly/gitvault/issues/${n}`)).body as Issue;
  assert.equal(issue.state_reason, 'not_planned');
  const bad = await call('POST', `/repos/affinepoly/gitvault/issues/${n}/comments`, { body: ' ' });
  assert.equal(bad.status, 422);
});
