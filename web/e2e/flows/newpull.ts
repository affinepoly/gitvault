/**
 * Flow 5: a branch with an edited file, a pull request from it, an inline comment, close it.
 * The UI has no file editor or branch creation yet (checked and reported); the branch and the file
 * are then made through the API (git refs + contents), and everything else goes through the UI.
 */
import { RUN_ID, SLUG, api, check, seeText, step, type Session } from '../lib.ts';

export async function newPullFlow(s: Session, token: string) {
  const { page, rec } = s;
  await s.signIn(token);
  const branch = `e2e-${RUN_ID}`;
  const file = `e2e-${RUN_ID}.md`;
  const title = `e2e pull request ${RUN_ID}`;
  let number = 0;

  await step(s, 'UI: edit a file', async () => {
    await s.go(`/${SLUG}/blob/main/README.md`);
    const edit = page.getByRole('button', { name: /Edit/ }).first();
    await edit.waitFor();
    const label = (await edit.getAttribute('aria-label')) ?? '';
    const disabled = await edit.isDisabled();
    if (disabled) rec.add({ kind: 'unavailable', detail: `file editor: pencil is disabled ("${label}"); backend serves PUT /repos/${SLUG}/contents/{path}` });
    check(!disabled, `cannot edit a file in the UI: "${label}"`);
  });

  await step(s, 'UI: create a branch', async () => {
    await s.go(`/${SLUG}/branches`);
    const create = page.getByRole('button', { name: /New branch/ });
    await create.waitFor();
    const disabled = await create.isDisabled();
    if (disabled) rec.add({ kind: 'unavailable', detail: `"New branch" is disabled ("${await create.getAttribute('title')}"); backend serves POST /repos/${SLUG}/git/refs` });
    check(!disabled, 'cannot create a branch in the UI');
  });

  await step(s, 'API setup: branch and file commit', async () => {
    const main = await api<{ object: { sha: string } }>(token, 'GET', `/repos/${SLUG}/git/refs/heads/main`);
    check(main.status === 200, `GET git/refs/heads/main -> ${main.status}`);
    const ref = await api(token, 'POST', `/repos/${SLUG}/git/refs`, { ref: `refs/heads/${branch}`, sha: main.data.object.sha });
    check(ref.status === 201, `POST git/refs -> ${ref.status} ${JSON.stringify(ref.data).slice(0, 200)}`);
    const content = Buffer.from(`# e2e ${RUN_ID}\n\nA file added by the e2e pass.\n`).toString('base64');
    const put = await api(token, 'PUT', `/repos/${SLUG}/contents/${file}`, { message: `Add ${file}`, content, branch });
    check(put.status === 201 || put.status === 200, `PUT contents -> ${put.status} ${JSON.stringify(put.data).slice(0, 200)}`);
  });

  await step(s, 'new branch and file visible in the UI', async () => {
    await s.go(`/${SLUG}/tree/${branch}`);
    // The branch was made outside the app: reload so its 30 s in-memory response cache starts empty.
    await page.reload({ waitUntil: 'domcontentloaded' });
    await s.settle();
    await page.getByRole('table', { name: 'Folders and files' }).getByRole('link', { name: `${file}, (File)` }).waitFor();
    await rec.screenshot(page, 'branch-tree');
  });

  await step(s, 'open a pull request from the branch', async () => {
    await s.go(`/${SLUG}/pull/new`);
    await page.getByRole('button', { name: 'Change compare branch' }).click();
    const item = page.getByRole('menuitemradio', { name: branch }).or(page.getByRole('option', { name: branch })).first();
    await item.waitFor();
    await item.click();
    await s.settle();
    let picked = ((await page.getByRole('button', { name: 'Change compare branch' }).textContent()) ?? '').includes(branch);
    if (!picked) {
      rec.note('pull/new: mouse click on a branch in the compare picker did not select it; used Enter instead');
      await item.focus().catch(() => {});
      await page.keyboard.press('Enter');
      await s.settle();
      picked = ((await page.getByRole('button', { name: 'Change compare branch' }).textContent()) ?? '').includes(branch);
    }
    if (!picked) {
      rec.note('pull/new: compare picker could not select the branch; opened #/…/pull/new?head=… instead');
      await s.go(`/${SLUG}/pull/new?head=${encodeURIComponent(branch)}`);
    }
    const picker = page.getByRole('dialog', { name: 'Select a branch' });
    if (await picker.isVisible()) {
      rec.note('pull/new: after picking the compare branch with the mouse the branch picker stays open (focus stays in its filter box, so typing goes there)');
      await rec.screenshot(page, 'compare-picker-stays-open');
      await page.keyboard.press('Escape');
      await picker.waitFor({ state: 'hidden' });
    }
    await seeText(page, file);
    await page.getByRole('textbox', { name: 'Pull request title' }).fill(title);
    await page.getByRole('group', { name: 'Pull request description' }).getByRole('textbox').fill(`Opened by the e2e pass (${RUN_ID}).`);
    await rec.screenshot(page, 'new-pull');
    await page.getByRole('button', { name: 'Create pull request' }).click();
    await page.waitForURL(/\/pull\/\d+/, { timeout: 8000 });
    await s.settle();
    number = Number(/\/pull\/(\d+)/.exec(page.url())?.[1]);
    await page.getByRole('heading', { name: new RegExp(title), level: 1 }).waitFor();
    await rec.screenshot(page, 'new-pull-created');
  });

  if (number) {
    const inline = `e2e single inline ${RUN_ID}`;
    await step(s, 'single inline comment on the new PR', async () => {
      await s.go(`/${SLUG}/pull/${number}/files`);
      const row = page.getByRole('row', { name: /A file added by the e2e pass/ });
      await row.hover();
      await row.getByRole('button', { name: 'Add comment' }).click();
      const group = page.getByRole('group', { name: 'Add diff comment' });
      await group.getByRole('textbox').fill(inline);
      await group.getByRole('button', { name: 'Comment', exact: true }).click();
      await s.settle();
      const stored = (await api<{ body: string }[]>(token, 'GET', `/repos/${SLUG}/pulls/${number}/comments`)).data.some((c) => c.body === inline);
      await rec.screenshot(page, 'new-pull-inline');
      check(stored, 'single inline comment not stored');
      await seeText(page, inline, 'inline comment not shown on Files changed after posting');
    });

    await step(s, 'inline comment thread shown in Conversation', async () => {
      await s.go(`/${SLUG}/pull/${number}`);
      const shown = await page.getByRole('main').getByText(inline).count();
      if (!shown) await rec.screenshot(page, 'conversation-without-thread');
      const events = (await api<{ event: string }[]>(token, 'GET', `/repos/${SLUG}/issues/${number}/timeline`)).data.map((e) => e.event);
      check(shown > 0, `the review thread with "${inline}" is not shown in Conversation (sidebar lists dev as reviewer; GET /issues/${number}/timeline returns [${events.join(', ')}])`);
    });

    await step(s, 'close the pull request', async () => {
      await s.go(`/${SLUG}/pull/${number}`);
      await page.getByRole('button', { name: 'Close pull request' }).click();
      await s.settle();
      const pr = (await api<{ state: string }>(token, 'GET', `/repos/${SLUG}/pulls/${number}`)).data;
      check(pr.state === 'closed', `server state ${pr.state}`);
      await seeText(page, /Closed/);
      await page.getByRole('button', { name: /Reopen pull request/ }).waitFor();
      await rec.screenshot(page, 'new-pull-closed');
    });
  }

  await step(s, 'cleanup: delete the branch', async () => {
    const del = await api(token, 'DELETE', `/repos/${SLUG}/git/refs/heads/${branch}`);
    check(del.status === 204, `DELETE git/refs/heads/${branch} -> ${del.status}`);
  });
}
