/** Flow 4: pull request #3 (tabs, diff, inline comment, review, merge, "Closes #2"). */
import { RUN_ID, SLUG, api, check, seeText, step, type Session } from '../lib.ts';

const PR = Number(process.env.GITVAULT_E2E_PR ?? 3);
const CLOSES = Number(process.env.GITVAULT_E2E_CLOSES ?? 2);

interface PullJson {
  state: string;
  merged?: boolean;
  merged_at?: string | null;
  merge_commit_sha?: string | null;
  head: { ref: string };
  base: { ref: string };
}

export async function pullsFlow(s: Session, token: string) {
  const { page, rec } = s;
  await s.signIn(token);
  const initial = (await api<PullJson>(token, 'GET', `/repos/${SLUG}/pulls/${PR}`)).data;
  const wasOpen = initial.state === 'open';
  if (!wasOpen) rec.note(`PR #${PR} is already ${initial.merged ? 'merged' : initial.state}: review and merge steps are skipped (reseed for a full run)`);

  await step(s, 'pull request list', async () => {
    await s.go(`/${SLUG}/pulls`);
    await page.getByRole('heading', { name: 'Pull requests', level: 1 }).waitFor();
    if (wasOpen) await page.getByRole('list', { name: 'Search results' }).getByRole('link', { name: 'Add a contributing guide' }).waitFor();
    await rec.screenshot(page, 'pulls');
  });

  await step(s, `open #${PR}: Conversation`, async () => {
    await s.go(`/${SLUG}/pull/${PR}`);
    await page.getByRole('heading', { name: new RegExp(`#${PR}`), level: 1 }).waitFor();
    await page.getByRole('navigation', { name: 'Pull request navigation' }).waitFor();
    await seeText(page, /Closes/);
    await rec.screenshot(page, 'pr-conversation');
  });

  await step(s, 'Commits tab', async () => {
    await page.getByRole('link', { name: /^Commits/ }).click();
    await s.settle();
    await page.getByRole('region', { name: 'Commits' }).getByRole('link', { name: 'Add a contributing guide' }).waitFor();
    await rec.screenshot(page, 'pr-commits');
  });

  await step(s, 'Files changed tab: diff renders', async () => {
    await page.getByRole('link', { name: /^Files changed/ }).click();
    await s.settle();
    const grid = page.getByRole('grid', { name: 'Diff for: CONTRIBUTING.md' });
    await grid.waitFor();
    await grid.getByRole('row', { name: /Open an issue first/ }).waitFor();
    await rec.screenshot(page, 'pr-files');
  });

  const inline = `e2e inline ${RUN_ID}`;
  const summary = `e2e review ${RUN_ID}`;
  if (wasOpen) {
    await step(s, 'inline comment: start a review', async () => {
      const row = page.getByRole('row', { name: /3 \+ Open an issue first/ });
      await row.hover();
      await row.getByRole('button', { name: 'Add comment' }).click();
      const group = page.getByRole('group', { name: 'Add diff comment' });
      await group.getByRole('textbox').fill(inline);
      await group.getByRole('button', { name: 'Start a review' }).click();
      await s.settle();
      await seeText(page, inline);
      await seeText(page, /Pending/);
      await rec.screenshot(page, 'pr-pending-comment');
    });

    await step(s, 'submit the review (Comment)', async () => {
      await page.getByRole('button', { name: /Submit review|Finish your review/ }).first().click();
      const dialog = page.getByRole('dialog', { name: 'Finish your review' });
      await dialog.getByRole('textbox').fill(summary);
      await dialog.getByRole('radio', { name: /^Comment/ }).check();
      await dialog.getByRole('button', { name: /^Submit review/ }).click();
      await dialog.waitFor({ state: 'hidden' });
      await s.settle();
      const reviews = (await api<{ state: string; body: string }[]>(token, 'GET', `/repos/${SLUG}/pulls/${PR}/reviews`)).data;
      const comments = (await api<{ body: string; pull_request_review_id?: number | null }[]>(token, 'GET', `/repos/${SLUG}/pulls/${PR}/comments`)).data;
      check(reviews.some((r) => r.body === summary && r.state === 'COMMENTED'), `no COMMENTED review "${summary}" on the server: ${JSON.stringify(reviews.map((r) => [r.state, r.body]))}`);
      check(comments.some((c) => c.body === inline), 'inline comment not stored on the server');
      const pending = comments.find((c) => c.body === inline);
      check(pending?.pull_request_review_id, 'inline comment is not attached to the review (pull_request_review_id empty)');
    });

    await step(s, 'review appears in Conversation', async () => {
      await page.getByRole('link', { name: /^Conversation/ }).click();
      await s.settle();
      await rec.screenshot(page, 'pr-conversation-review');
      await seeText(page, summary, `review summary "${summary}" not shown in Conversation`);
      await seeText(page, inline, `inline comment "${inline}" not shown in Conversation`);
      const tab = (await page.getByRole('link', { name: /^Conversation/ }).textContent()) ?? '';
      if (/\(0\)/.test(tab)) rec.note(`Conversation tab counter still "${tab.trim()}" after a review with an inline comment`);
    });

    await step(s, 'merge (merge commit)', async () => {
      await s.go(`/${SLUG}/pull/${PR}`);
      const merge = page.getByRole('region', { name: 'Merge' });
      await merge.getByRole('button', { name: 'Select merge method' }).click();
      const method = page.getByRole('menuitemradio', { name: /Create a merge commit/ });
      if (await method.count()) await method.click();
      else await page.keyboard.press('Escape');
      await merge.getByRole('button', { name: /^(Merge pull request|Create a merge commit)$/ }).click();
      const confirm = page.getByRole('button', { name: /^Confirm merge/ });
      await confirm.waitFor({ timeout: 5000 });
      await rec.screenshot(page, 'pr-confirm-merge');
      await confirm.click();
      await s.settle(800);
      const pr = (await api<PullJson>(token, 'GET', `/repos/${SLUG}/pulls/${PR}`)).data;
      check(pr.merged || pr.merged_at, `server says the PR is not merged (state ${pr.state})`);
      await seeText(page, /Merged/, 'state label does not show Merged');
      await rec.screenshot(page, 'pr-merged');
    });
  }

  await step(s, 'merged state after reload', async () => {
    await s.go(`/${SLUG}/pull/${PR}`);
    const pr = (await api<PullJson>(token, 'GET', `/repos/${SLUG}/pulls/${PR}`)).data;
    if (!pr.merged && !pr.merged_at) throw new Error('PR is not merged; nothing to check');
    await seeText(page, /Merged/);
    const text = await s.mainText();
    check(/merged \d+ commits? into/.test(text) || /merged commit/.test(text), `header does not say "merged N commit into": ${text.slice(0, 200)}`);
    await rec.screenshot(page, 'pr-merged-reload');
  });

  await step(s, 'main branch has the merged file', async () => {
    await s.go(`/${SLUG}/tree/main`);
    await page.getByRole('table', { name: 'Folders and files' }).getByRole('link', { name: /CONTRIBUTING\.md/ }).waitFor();
    const history = (await page.getByRole('link', { name: /\d+ Commits?/ }).textContent()) ?? '';
    rec.note(`main after merge: history link "${history.trim()}"`);
    await rec.screenshot(page, 'main-after-merge');
  });

  await step(s, `"Closes #${CLOSES}" closed issue #${CLOSES}`, async () => {
    const issue = (await api<{ state: string; state_reason?: string | null }>(token, 'GET', `/repos/${SLUG}/issues/${CLOSES}`)).data;
    await s.go(`/${SLUG}/issues/${CLOSES}`);
    await rec.screenshot(page, `issue-${CLOSES}-after-merge`);
    check(issue.state === 'closed', `issue #${CLOSES} is still ${issue.state} after merging a PR whose body says "Closes #${CLOSES}" (legacy closes it)`);
    await seeText(page, /Closed/);
  });

  await step(s, 'merged PR in the closed list', async () => {
    await s.go(`/${SLUG}/pulls`);
    await page.getByRole('link', { name: /^Closed/ }).first().click();
    await s.settle();
    await page.getByRole('list', { name: 'Search results' }).getByRole('link', { name: 'Add a contributing guide' }).waitFor();
  });
}
