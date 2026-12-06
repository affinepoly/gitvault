/** Flow 6: repository settings (rename, features, collaborators, branch protection, webhooks, deploy keys, autolinks, secrets). */
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import path from 'node:path';
import { OUT, OWNER, REPO, RUN_ID, SLUG, api, check, seeText, step, type Session } from '../lib.ts';

const RENAMED = `${REPO}2`;
/** A fresh ed25519 public key (ssh-keygen), or a fixed throwaway one when ssh-keygen is missing. */
function deployKey(): string {
  try {
    const dir = mkdtempSync(path.join(OUT, 'key-'));
    execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-C', `e2e-${RUN_ID}`, '-f', path.join(dir, 'k')]);
    const pub = readFileSync(path.join(dir, 'k.pub'), 'utf8').trim();
    rmSync(dir, { recursive: true, force: true });
    return pub;
  } catch {
    return 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAMjxbJ2cyQAem1TPLNyn3WlFDIhH0nuhXGXrA3JdRDI e2e-deploy-key';
  }
}

export async function settingsFlow(s: Session, token: string) {
  const { page, rec } = s;
  await s.signIn(token);
  const settings = (sub = '') => `/${SLUG}/settings${sub ? `/${sub}` : ''}`;

  let renamed = false;
  await step(s, 'General: rename to hello2', async () => {
    await s.go(settings());
    const name = page.getByRole('textbox', { name: 'Repository name' });
    await name.fill(RENAMED);
    await page.getByText(new RegExp(`${RENAMED} is available|repository ${RENAMED} already exists`)).first().waitFor();
    if (await page.getByText(`The repository ${RENAMED} already exists`).count()) {
      const alias = await api<{ full_name: string }>(token, 'GET', `/repos/${OWNER}/${RENAMED}`);
      await rec.screenshot(page, 'rename-blocked');
      throw new Error(`cannot rename to ${RENAMED}: "already exists" because GET /repos/${OWNER}/${RENAMED} -> ${alias.status} returns ${alias.data.full_name} (a former name is served as a 200 alias, legacy answers 301)`);
    }
    await page.getByRole('button', { name: 'Rename', exact: true }).click();
    await s.settle(800);
    const r = await api<{ name?: string }>(token, 'GET', `/repos/${OWNER}/${RENAMED}`);
    renamed = r.data?.name === RENAMED;
    check(renamed, `GET /repos/${OWNER}/${RENAMED} -> ${r.status} (name ${r.data?.name}) after rename`);
    check(page.url().includes(`/${OWNER}/${RENAMED}/`), `URL not updated to the new name: ${s.rel(page.url())}`);
    await rec.screenshot(page, 'renamed');
    const old = await api<{ full_name?: string }>(token, 'GET', `/repos/${SLUG}`);
    rec.note(`after rename, GET /repos/${SLUG} -> ${old.status} ${old.data?.full_name ?? ''} (fetch follows redirects)`);
  });

  if (renamed) await step(s, 'General: rename back to hello', async () => {
    try {
      if (!page.url().includes(`/${OWNER}/${RENAMED}/`)) await s.go(`/${OWNER}/${RENAMED}/settings`);
      const name = page.getByRole('textbox', { name: 'Repository name' });
      await name.fill(REPO);
      await page.waitForTimeout(600);
      const exists = await page.getByText(`The repository ${REPO} already exists`).count();
      if (exists) {
        await rec.screenshot(page, 'rename-back-blocked');
        throw new Error(`cannot rename back: the form says "The repository ${REPO} already exists" because GET /repos/${SLUG} answers 200 with the renamed repository (old-name alias) and the check does not compare the id/name`);
      }
      await page.getByRole('button', { name: 'Rename', exact: true }).click();
      await s.settle(800);
      check(page.url().includes(`/${SLUG}/`), `URL not back to ${SLUG}: ${s.rel(page.url())}`);
    } finally {
      // Never leave the repository renamed.
      const back = await api(token, 'GET', `/repos/${OWNER}/${RENAMED}`);
      const orig = await api<{ name: string }>(token, 'GET', `/repos/${SLUG}`);
      if (back.status === 200 && orig.data?.name !== REPO) {
        await api(token, 'PATCH', `/repos/${OWNER}/${RENAMED}`, { name: REPO });
        rec.note(`rename back through the UI did not happen; restored ${SLUG} through the API`);
      }
    }
    const r = await api<{ name: string }>(token, 'GET', `/repos/${SLUG}`);
    check(r.status === 200 && r.data.name === REPO, `repository is not called ${REPO} again (GET -> ${r.status})`);
  });

  // Whatever happened above, leave the repository under its original name.
  const current = await api<{ name?: string }>(token, 'GET', `/repos/${SLUG}`);
  if (current.data?.name && current.data.name !== REPO) {
    await api(token, 'PATCH', `/repos/${OWNER}/${current.data.name}`, { name: REPO });
    rec.note(`restored the repository name ${current.data.name} -> ${REPO} through the API`);
  }

  const toggleFeature = async (label: string, field: 'has_projects' | 'has_discussions') => {
    await s.go(settings());
    const box = page.getByRole('checkbox', { name: label });
    const before = await box.isChecked();
    await box.click();
    await s.settle(600);
    const mid = (await api<Record<string, unknown>>(token, 'GET', `/repos/${SLUG}`)).data[field];
    await s.go(settings());
    const shownAfterReload = await box.isChecked();
    if (shownAfterReload !== before) await box.click();
    await s.settle(600);
    const after = (await api<Record<string, unknown>>(token, 'GET', `/repos/${SLUG}`)).data[field];
    check(mid === !before, `PATCH {${field}: ${!before}} -> 200 but GET returns ${field}: ${String(mid)}; the checkbox showed the change until reload`);
    check(after === before, `${field} not restored (${String(after)})`);
  };
  await step(s, 'General: toggle a feature (Projects)', () => toggleFeature('Projects', 'has_projects'));
  await step(s, 'General: toggle Discussions', () => toggleFeature('Discussions', 'has_discussions'));

  await step(s, 'Collaborators', async () => {
    s.expect4xx = [/\/collaborators/];
    await s.go(settings('access'));
    await page.getByRole('heading', { name: 'Collaborators and teams' }).waitFor();
    await rec.screenshot(page, 'collaborators');
    const na = await page.getByRole('heading', { name: 'Not available yet' }).count();
    check(!na, `Collaborators: "Not available yet" (GET /repos/${SLUG}/collaborators -> 404)`);
  });

  await step(s, 'Rulesets page', async () => {
    await s.go(settings('rules'));
    await page.getByRole('heading', { name: 'Rulesets', level: 1 }).waitFor();
  });

  let protectedOk = false;
  await step(s, 'Branches: create a protection rule on main', async () => {
    await s.go(settings('branches'));
    await page.getByRole('link', { name: 'Add classic branch protection rule' }).click();
    await s.settle();
    await page.getByRole('textbox', { name: /Branch name pattern/ }).fill('main');
    await page.getByRole('checkbox', { name: 'Require a pull request before merging' }).check();
    // Legacy lets admins (the owner) bypass the rule unless enforce_admins is on.
    await page.getByRole('checkbox', { name: 'Do not allow bypassing the above settings' }).check();
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await s.settle(800);
    const prot = await api<{ enforce_admins?: { enabled: boolean } }>(token, 'GET', `/repos/${SLUG}/branches/main/protection`);
    await rec.screenshot(page, 'protection-created');
    check(prot.status === 200, `GET branches/main/protection -> ${prot.status} after creating the rule`);
    check(prot.data.enforce_admins?.enabled === true, `enforce_admins not saved: ${JSON.stringify(prot.data.enforce_admins)}`);
    protectedOk = true;
    await s.go(settings('branches'));
    await seeText(page, 'main');
  });

  await step(s, 'protected main: direct edit is blocked', async () => {
    check(protectedOk, 'no protection rule to test');
    s.expect4xx = [/\/contents\//];
    const before = await api<{ sha: string }>(token, 'GET', `/repos/${SLUG}/contents/README.md?ref=main`);
    // In the web editor: commit directly to main; the server refuses and the dialog shows its message.
    await s.go(`/${SLUG}/edit/main/README.md`);
    const editor = page.getByRole('textbox', { name: /file contents/ });
    await editor.waitFor();
    await editor.press('Control+End');
    await editor.pressSequentially(`\ndirect write ${RUN_ID}\n`);
    await page.getByRole('button', { name: 'Commit changes...' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('radio', { name: /Commit directly to the/ }).check();
    await dialog.getByRole('button', { name: 'Commit changes' }).click();
    const flash = dialog.getByRole('alert');
    await flash.waitFor();
    const message = (await flash.textContent()) ?? '';
    await rec.screenshot(page, 'protected-direct-edit');
    rec.note(`editor on protected main: "${message.slice(0, 200)}"`);
    check(/There was an error committing your changes: \S/.test(message), `no server message in the editor: "${message}"`);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    const after = await api<{ sha: string }>(token, 'GET', `/repos/${SLUG}/contents/README.md?ref=main`);
    check(after.data.sha === before.data.sha, 'README.md on protected main changed');
    // The same through the API.
    const content = Buffer.from(`direct write ${RUN_ID}\n`).toString('base64');
    const put = await api<{ message?: string }>(token, 'PUT', `/repos/${SLUG}/contents/e2e-direct-${RUN_ID}.txt`, { message: 'direct write to protected main', content, branch: 'main' });
    rec.note(`direct PUT contents on protected main -> ${put.status} ${put.data?.message ?? ''}`);
    check(put.status >= 400, `a direct commit to protected main was accepted (PUT contents -> ${put.status})`);
  });

  await step(s, 'Branches: delete the protection rule', async () => {
    await s.go(settings('branches'));
    await page.getByRole('button', { name: 'Delete branch protection rule for main' }).click();
    const dialog = page.getByRole('dialog');
    if (await dialog.count()) {
      await dialog.getByRole('button', { name: /I understand|Delete/ }).last().click();
    }
    await s.settle(800);
    s.expect4xx = [/\/branches\/main\/protection/];
    const prot = await api(token, 'GET', `/repos/${SLUG}/branches/main/protection`);
    check(prot.status === 404, `protection still there (GET -> ${prot.status})`);
  });

  const hookUrl = 'http://127.0.0.1:9';
  await step(s, 'Webhooks: list', async () => {
    s.expect4xx = [/\/hooks/];
    await s.go(settings('hooks'));
    await page.getByRole('heading', { name: 'Webhooks', level: 1 }).waitFor();
    await rec.screenshot(page, 'hooks');
    check(!(await page.getByRole('heading', { name: 'Not available yet' }).count()), `Webhooks: "Not available yet" (GET /repos/${SLUG}/hooks -> 404)`);
  });

  await step(s, 'Webhooks: URL validation', async () => {
    await s.go(settings('hooks/new'));
    const url = page.getByRole('textbox', { name: /Payload URL/ });
    await url.fill('not a url');
    await page.getByRole('button', { name: 'Add webhook' }).click();
    await s.settle();
    const invalid = await url.evaluate((el: HTMLInputElement) => !el.validity.valid || el.getAttribute('aria-invalid') === 'true');
    const msg = (await s.mainText()).match(/(invalid|must be|not a valid)[^.]{0,80}/i)?.[0] ?? '';
    rec.note(`webhook form with "not a url": ${invalid || msg ? `rejected (${msg || 'browser validation'})` : 'not rejected client-side'}`);
    check(invalid || msg, 'an invalid payload URL is not rejected');
  });

  // Like GitHub, the server refuses hook URLs that are not reachable over the public Internet
  // (loopback, private and link-local addresses): 422 with the reason, shown on the form.
  await step(s, 'Webhooks: loopback URL is refused (http://127.0.0.1:9)', async () => {
    s.expect4xx = [/\/hooks$/];
    await s.go(settings('hooks/new'));
    await page.getByRole('textbox', { name: /Payload URL/ }).fill(hookUrl);
    await page.getByRole('button', { name: 'Add webhook' }).click();
    const flash = page.getByRole('alert').filter({ hasText: /422/ });
    await flash.waitFor();
    const message = (await flash.textContent()) ?? '';
    await rec.screenshot(page, 'hook-refused');
    check(/public Internet/i.test(message), `refusal without the server's reason: "${message}"`);
    const hooks = await api<{ id: number; config: { url: string } }[]>(token, 'GET', `/repos/${SLUG}/hooks`);
    const created = Array.isArray(hooks.data) ? hooks.data.find((h) => h.config?.url === hookUrl) : undefined;
    if (created) await api(token, 'DELETE', `/repos/${SLUG}/hooks/${created.id}`);
    check(!created, 'a webhook to a loopback URL was created');
  });

  // A public URL (example.com is reserved for documentation) is accepted; the hook is removed again.
  const publicHookUrl = `https://example.com/gitvault-e2e-${RUN_ID}`;
  await step(s, 'Webhooks: create and delete (https://example.com)', async () => {
    await s.go(settings('hooks/new'));
    await page.getByRole('textbox', { name: /Payload URL/ }).fill(publicHookUrl);
    await page.getByRole('button', { name: 'Add webhook' }).click();
    await s.settle(800);
    await rec.screenshot(page, 'hook-created');
    const hooks = await api<{ id: number; config: { url: string } }[]>(token, 'GET', `/repos/${SLUG}/hooks`);
    const created = Array.isArray(hooks.data) ? hooks.data.find((h) => h.config?.url === publicHookUrl) : undefined;
    check(created, `webhook not created (GET /repos/${SLUG}/hooks -> ${hooks.status}): "${(await s.mainText()).slice(0, 200)}"`);
    const del = await api(token, 'DELETE', `/repos/${SLUG}/hooks/${created.id}`);
    check(del.status === 204, `DELETE hook -> ${del.status}`);
  });

  const keyTitle = `e2e key ${RUN_ID}`;
  await step(s, 'Deploy keys: add', async () => {
    await s.go(settings('keys'));
    await page.getByRole('link', { name: 'Add deploy key' }).click();
    await s.settle();
    await page.getByRole('textbox', { name: 'Title' }).fill(keyTitle);
    await page.getByRole('textbox', { name: 'Key' }).fill(deployKey());
    await page.getByRole('button', { name: 'Add key' }).click();
    await s.settle(800);
    await seeText(page, keyTitle);
    await rec.screenshot(page, 'deploy-key');
    const secure = await page.evaluate(() => window.isSecureContext);
    const fingerprint = await page.getByText(/SHA256:/).count();
    check(fingerprint > 0, `deploy key listed without its SHA256 fingerprint${secure ? '' : ' (page is not a secure context: crypto.subtle is undefined, uncaught "reading \'digest\'")'}`);
  });

  await step(s, 'Deploy keys: delete', async () => {
    await s.go(settings('keys'));
    const row = page.locator('li, div').filter({ hasText: keyTitle }).filter({ has: page.getByRole('button', { name: /Delete/ }) }).last();
    await row.getByRole('button', { name: /Delete/ }).click();
    const dialog = page.getByRole('dialog');
    if (await dialog.count()) await dialog.getByRole('button', { name: /I understand|Delete/ }).last().click();
    await s.settle(800);
    const keys = (await api<{ title: string }[]>(token, 'GET', `/repos/${SLUG}/keys`)).data;
    check(!keys.some((k) => k.title === keyTitle), 'deploy key still listed by the API');
  });

  const prefix = `E2E${RUN_ID.slice(-6)}-`;
  await step(s, 'Autolinks: add', async () => {
    await s.go(settings('key_links'));
    await page.getByRole('link', { name: 'Add autolink reference' }).click();
    await s.settle();
    await page.getByRole('textbox', { name: /Reference prefix/ }).fill(prefix);
    await page.getByRole('textbox', { name: /Target URL/ }).fill('https://example.invalid/ticket/<num>');
    await page.getByRole('button', { name: 'Add autolink reference' }).click();
    await s.settle(800);
    await seeText(page, prefix);
    await rec.screenshot(page, 'autolink');
  });

  await step(s, 'Autolinks: delete', async () => {
    await s.go(settings('key_links'));
    const row = page.locator('li, div').filter({ hasText: prefix }).filter({ has: page.getByRole('button', { name: /Delete|Remove/ }) }).last();
    await row.getByRole('button', { name: /Delete|Remove/ }).click();
    const dialog = page.getByRole('dialog');
    if (await dialog.count()) await dialog.getByRole('button', { name: /I understand|Delete/ }).last().click();
    await s.settle(800);
    const links = (await api<{ key_prefix: string }[]>(token, 'GET', `/repos/${SLUG}/autolinks`)).data;
    check(!links.some((l) => l.key_prefix === prefix), 'autolink still listed by the API');
  });

  const secretName = `E2E_SECRET_${RUN_ID}`;
  const secretValue = `e2e-value-${RUN_ID}-do-not-show`;
  await step(s, 'Secrets: create', async () => {
    s.expect4xx = [/\/actions\/secrets/, /\/environments/];
    await s.go(settings('secrets/actions'));
    await rec.screenshot(page, 'secrets');
    await s.go(settings('secrets/actions/new'));
    const na = await page.getByRole('heading', { name: 'Not available yet' }).count();
    check(!na, `New secret: "Not available yet" (GET /repos/${SLUG}/actions/secrets/public-key -> 404)`);
    await page.getByRole('textbox', { name: /Name/ }).fill(secretName);
    await page.getByRole('textbox', { name: /Secret|Value/ }).fill(secretValue);
    await page.getByRole('button', { name: /Add secret/ }).click();
    await s.settle(800);
    await seeText(page, secretName);
  });

  await step(s, 'Secrets: value never displayed', async () => {
    await s.go(settings('secrets/actions'));
    const html = await page.content();
    check(!html.includes(secretValue), 'secret value appears in the page');
  });
}
