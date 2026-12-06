/** Flow 3: issue list filters, issue #1 (comment, edit, labels, assignee, close/reopen), new issue with Markdown. */
import { OWNER, RUN_ID, SLUG, api, check, seeText, step, type Session } from '../lib.ts';

interface IssueJson {
  number: number;
  state: string;
  title: string;
  body?: string | null;
  labels: { name: string }[];
  assignees: { login: string }[];
  pull_request?: unknown;
}

export async function issuesFlow(s: Session, token: string) {
  const { page, rec } = s;
  await s.signIn(token);
  // Precondition: issue #1 open (another session or an interrupted run may have closed it).
  const one = await api<IssueJson>(token, 'GET', `/repos/${SLUG}/issues/1`);
  if (one.data.state !== 'open') {
    await api(token, 'PATCH', `/repos/${SLUG}/issues/1`, { state: 'open' });
    rec.note('issue #1 was closed before the flow started; reopened it through the API');
  }
  const listItems = () => page.getByRole('list', { name: 'Search results' }).getByRole('listitem');
  const listTitles = async () => (await page.getByRole('list', { name: 'Search results' }).getByRole('heading', { level: 3 }).allTextContents()).map((t) => t.trim());

  await step(s, 'issue list (open)', async () => {
    await s.go(`/${SLUG}/issues`);
    await page.getByRole('heading', { name: 'Issues', level: 1 }).waitFor();
    await listItems().first().waitFor();
    const titles = await listTitles();
    const open = await api<IssueJson[]>(token, 'GET', `/repos/${SLUG}/issues?state=open&per_page=100`);
    const openIssues = open.data.filter((i) => !i.pull_request);
    const tabText = (await page.getByRole('link', { name: /^Open/ }).first().textContent()) ?? '';
    const shown = Number(/\((\d+)\)/.exec(tabText)?.[1] ?? NaN);
    await rec.screenshot(page, 'issues-open');
    check(titles.length === openIssues.length, `list shows ${titles.length} open issues, API has ${openIssues.length}`);
    check(shown === titles.length, `"Open (${shown})" counter but ${titles.length} issues listed (the open pull request #3 seems to be counted)`);
  });

  await step(s, 'filter: closed', async () => {
    await page.getByRole('link', { name: /^Closed/ }).first().click();
    await s.settle();
    const q = await page.getByRole('textbox', { name: 'Search Issues' }).inputValue();
    check(/state:closed|is:closed/.test(q), `search box did not switch to closed: "${q}"`);
    await rec.screenshot(page, 'issues-closed');
  });

  await step(s, 'filter: label bug', async () => {
    await s.go(`/${SLUG}/issues`);
    await page.getByRole('button', { name: 'Filter by labels' }).click();
    await page.getByRole('option', { name: /^bug/ }).click();
    await page.keyboard.press('Escape');
    await s.settle();
    const q = await page.getByRole('textbox', { name: 'Search Issues' }).inputValue();
    check(/label:"?bug/.test(q), `search box has no label:bug: "${q}"`);
    const labelled = (await api<IssueJson[]>(token, 'GET', `/repos/${SLUG}/issues?state=open&labels=bug&per_page=100`)).data.filter((i) => !i.pull_request);
    // The list keeps the previous results until the filtered search answers: poll for a while.
    let titles = await listTitles();
    for (let i = 0; i < 10 && titles.length !== labelled.length; i++) {
      await page.waitForTimeout(500);
      titles = await listTitles();
    }
    await rec.screenshot(page, 'issues-label-bug');
    check(titles.length === labelled.length, `label:bug shows ${titles.length} issues, API has ${labelled.length}: ${titles.join(', ')}`);
  });

  await step(s, 'filter: author', async () => {
    await s.go(`/${SLUG}/issues`);
    await page.getByRole('button', { name: 'Filter by author' }).click();
    await page.getByRole('option', { name: OWNER, exact: true }).click();
    await page.keyboard.press('Escape');
    await s.settle();
    const q = await page.getByRole('textbox', { name: 'Search Issues' }).inputValue();
    check(new RegExp(`author:${OWNER}`).test(q), `search box has no author:${OWNER}: "${q}"`);
    check((await listItems().count()) > 0, `author:${OWNER} lists nothing`);
  });

  await step(s, 'filter: typed qualifiers', async () => {
    await s.go(`/${SLUG}/issues`);
    const box = page.getByRole('textbox', { name: 'Search Issues' });
    await box.fill('is:issue state:open contributing');
    await box.press('Enter');
    await s.settle();
    const titles = await listTitles();
    check(titles.some((t) => /contributing/i.test(t)), `free-text "contributing" lists: ${titles.join(', ') || 'nothing'}`);
    check(titles.every((t) => /contributing/i.test(t)), `free-text "contributing" also lists: ${titles.join(', ')}`);
  });

  const commentText = `e2e comment ${RUN_ID}`;
  // Timeline entries are not listitems: the innermost block holding the text and its actions button.
  const commentBox = (text: string) =>
    page
      .locator('div')
      .filter({ hasText: text })
      .filter({ has: page.getByRole('button', { name: 'Comment actions' }) })
      .last();
  await step(s, 'open issue #1', async () => {
    await s.go(`/${SLUG}/issues`);
    await page.getByRole('link', { name: 'README does not say how to run the server' }).click();
    await s.settle();
    check(/\/issues\/1$/.test(page.url()), `not on issue #1: ${page.url()}`);
    await page.getByRole('heading', { name: /README does not say how to run the server/, level: 1 }).waitFor();
    await rec.screenshot(page, 'issue-1');
  });

  await step(s, 'add a comment', async () => {
    const box = page.getByRole('textbox', { name: 'Add a comment' });
    await box.fill(`${commentText} with **bold**`);
    await page.getByRole('button', { name: 'Comment', exact: true }).click();
    const inTimeline = page.getByRole('main').getByText(commentText);
    const shownLive = await inTimeline
      .first()
      .waitFor({ timeout: 6000 })
      .then(() => true)
      .catch(() => false);
    if (!shownLive) await rec.screenshot(page, 'comment-not-shown');
    await s.go(`/${SLUG}`);
    await s.go(`/${SLUG}/issues/1`);
    await page.reload({ waitUntil: 'domcontentloaded' });
    await s.settle();
    const shownAfterReload = await inTimeline
      .first()
      .waitFor({ timeout: 6000 })
      .then(() => true)
      .catch(() => false);
    if (!shownAfterReload) await rec.screenshot(page, 'comment-missing-after-reload');
    const stored = (await api<{ body: string }[]>(token, 'GET', `/repos/${SLUG}/issues/1/comments?per_page=100`)).data.some((c) => c.body.includes(commentText));
    check(stored, 'comment was not stored on the server');
    check(shownLive, `posted comment does not appear in the timeline until the page is reloaded (after reload: ${shownAfterReload ? 'shown' : 'still missing'})`);
    check(shownAfterReload, 'comment missing after reload');
    check((await page.locator('strong', { hasText: 'bold' }).count()) > 0, 'comment Markdown (**bold**) not rendered');
  });

  await step(s, 'reload shows fresh data (browser HTTP cache)', async () => {
    await s.setHttpCache(true);
    try {
      await s.go(`/${SLUG}/issues/2`);
      const tag = `e2e cache probe ${RUN_ID}`;
      await api(token, 'POST', `/repos/${SLUG}/issues/2/comments`, { body: tag });
      await page.reload({ waitUntil: 'domcontentloaded' });
      await s.settle(1000);
      const shown = await page.getByRole('main').getByText(tag).count();
      if (!shown) await rec.screenshot(page, 'stale-after-reload');
      check(shown > 0, `a comment added before a reload is missing after it: GET /api/repos/${SLUG}/issues/2/timeline is served from the browser cache (Cache-Control: private, max-age=60; the app's fetch does not revalidate)`);
    } finally {
      if (process.env.GITVAULT_E2E_HTTP_CACHE !== '1') await s.setHttpCache(false);
    }
  });

  await step(s, 'edit the comment', async () => {
    await s.go(`/${SLUG}/issues/1`);
    const item = commentBox(commentText);
    await item.getByRole('button', { name: 'Comment actions' }).click();
    await page.getByRole('menuitem', { name: 'Edit' }).click();
    const group = page.getByRole('group', { name: 'Edit comment' });
    await group.getByRole('textbox').fill(`${commentText} (edited)`);
    await group.getByRole('button', { name: 'Update comment' }).click();
    await seeText(page, `${commentText} (edited)`);
    await s.go(`/${SLUG}/issues/1`);
    await seeText(page, `${commentText} (edited)`, 'edited comment not kept after reload');
    await rec.screenshot(page, 'issue-1-edited');
  });

  // Toggle one option of a sidebar picker; the change is committed when the panel closes.
  const pick = async (button: string, option: RegExp) => {
    await page.getByRole('button', { name: button }).click();
    const opt = page.getByRole('option', { name: option });
    await opt.waitFor();
    await page.waitForTimeout(400); // a click right after the panel opens is lost
    const before = await opt.getAttribute('aria-selected');
    await opt.click();
    check((await opt.getAttribute('aria-selected')) !== before, `${button}: clicking the option did not toggle it`);
    await page.keyboard.press('Escape');
  };
  const labelsOf = async () => (await api<IssueJson>(token, 'GET', `/repos/${SLUG}/issues/1`)).data.labels.map((l) => l.name);
  const toggleBug = async () => {
    await pick('Edit Labels', /^bug/);
    await s.settle();
  };
  await step(s, 'remove and re-add label bug', async () => {
    const before = await labelsOf();
    await toggleBug();
    const mid = await labelsOf();
    // Only the sidebar: the timeline's "added/removed bug" event links to the label too.
    const sidebarMid = await page.getByTestId('issue-viewer-metadata-container').getByRole('link', { name: /^bug/ }).count();
    await rec.screenshot(page, 'issue-1-label-toggled');
    await toggleBug();
    const after = await labelsOf();
    check(before.includes('bug') !== mid.includes('bug'), `label toggle not saved: before [${before}], after first toggle [${mid}]`);
    check(after.includes('bug') === before.includes('bug'), `label not restored: [${after}]`);
    check((sidebarMid > 0) === mid.includes('bug'), 'sidebar label list does not match the server after the toggle');
  });

  await step(s, 'assign yourself', async () => {
    await s.go(`/${SLUG}/issues/1`);
    const assign = page.getByRole('button', { name: 'Assign yourself' });
    if (await assign.count()) {
      await assign.click();
      await s.settle();
    }
    const data = (await api<IssueJson>(token, 'GET', `/repos/${SLUG}/issues/1`)).data;
    check(data.assignees.some((a) => a.login === OWNER), `server assignees: [${data.assignees.map((a) => a.login)}]`);
    await s.go(`/${SLUG}/issues/1`);
    check((await page.getByRole('button', { name: 'Assign yourself' }).count()) === 0, '"Assign yourself" still offered after assigning');
    await rec.screenshot(page, 'issue-1-assigned');
  });

  await step(s, 'unassign (restore)', async () => {
    await pick('Edit Assignees', new RegExp(`^${OWNER}`));
    await s.settle();
    const data = (await api<IssueJson>(token, 'GET', `/repos/${SLUG}/issues/1`)).data;
    check(!data.assignees.some((a) => a.login === OWNER), `still assigned on the server: [${data.assignees.map((a) => a.login)}]`);
  });

  await step(s, 'close issue', async () => {
    await s.go(`/${SLUG}/issues/1`);
    await page.getByRole('button', { name: 'Close issue' }).click();
    await s.settle();
    await page.getByRole('button', { name: 'Reopen issue' }).waitFor();
    const data = (await api<IssueJson>(token, 'GET', `/repos/${SLUG}/issues/1`)).data;
    check(data.state === 'closed', `server state ${data.state}`);
    await seeText(page, /Closed/);
    await rec.screenshot(page, 'issue-1-closed');
  });

  await step(s, 'reopen issue', async () => {
    await page.getByRole('button', { name: 'Reopen issue' }).click();
    await s.settle();
    await page.getByRole('button', { name: 'Close issue' }).waitFor();
    const data = (await api<IssueJson>(token, 'GET', `/repos/${SLUG}/issues/1`)).data;
    check(data.state === 'open', `server state ${data.state}`);
  });

  await step(s, 'timeline shows the state, label and assignee events', async () => {
    const events = (await api<{ event: string }[]>(token, 'GET', `/repos/${SLUG}/issues/1/timeline?per_page=100`)).data.map((e) => e.event);
    const missing = ['closed', 'reopened', 'labeled', 'unlabeled', 'assigned', 'unassigned'].filter((e) => !events.includes(e));
    await s.go(`/${SLUG}/issues/1`);
    const text = await s.mainText();
    await rec.screenshot(page, 'issue-1-timeline');
    check(!missing.length, `GET /repos/${SLUG}/issues/1/timeline has no ${missing.join(', ')} events after those actions (only: ${[...new Set(events)].join(', ')}); the Activity list shows comments only`);
    check(/closed this/.test(text) && /reopened this/.test(text), 'Activity does not show "closed this" / "reopened this"');
  });

  const title = `e2e Markdown issue ${RUN_ID}`;
  const body = [
    '## Steps heading',
    '',
    'Some `inline code` and a [link to docs](https://example.invalid/docs).',
    '',
    '```rust',
    'fn main() { println!("hi"); }',
    '```',
    '',
    '- [ ] open task',
    '- [x] done task',
  ].join('\n');
  const checkMarkdown = async (where: string) => {
    const scope = page.locator('.markdown-body').filter({ hasText: 'Steps heading' }).first();
    await scope.waitFor({ timeout: 5000 }).catch(() => {
      throw new Error(`${where}: Markdown body not rendered`);
    });
    check((await scope.getByRole('heading', { name: 'Steps heading' }).count()) > 0, `${where}: "## Steps heading" not rendered as a heading`);
    check((await scope.locator('pre code').filter({ hasText: 'println!' }).count()) > 0, `${where}: code block not rendered`);
    check((await scope.getByRole('link', { name: 'link to docs' }).count()) > 0, `${where}: link not rendered`);
    check((await scope.getByRole('checkbox').count()) === 2, `${where}: task list not rendered as 2 checkboxes`);
  };
  let created = 0;
  await step(s, 'new issue: Markdown preview', async () => {
    await s.go(`/${SLUG}/issues`);
    await page.getByRole('link', { name: 'New issue' }).click();
    await s.settle();
    await page.getByRole('heading', { name: 'Create new issue' }).waitFor();
    await page.getByRole('textbox', { name: 'Title' }).fill(title);
    await page.getByRole('textbox', { name: 'Add a description' }).fill(body);
    await page.getByRole('tab', { name: 'Preview' }).click();
    await s.settle();
    await rec.screenshot(page, 'new-issue-preview');
    await checkMarkdown('preview');
    await page.getByRole('tab', { name: 'Write' }).click();
  });

  await step(s, 'new issue: create and render', async () => {
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await page.waitForURL(/\/issues\/\d+$/, { timeout: 8000 });
    await s.settle();
    created = Number(/\/issues\/(\d+)$/.exec(page.url())?.[1]);
    await page.getByRole('heading', { name: new RegExp(title), level: 1 }).waitFor();
    await rec.screenshot(page, 'new-issue-created');
    await checkMarkdown('created issue');
    const data = (await api<IssueJson>(token, 'GET', `/repos/${SLUG}/issues/${created}`)).data;
    check(data.body === body, 'stored body differs from what was typed');
  });

  if (created) {
    await step(s, 'new issue: close it (cleanup)', async () => {
      await page.getByRole('button', { name: 'Close issue' }).click();
      await page.getByRole('button', { name: 'Reopen issue' }).waitFor();
    });
  }
}
