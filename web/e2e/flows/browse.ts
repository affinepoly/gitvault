/** Flows 1 (sign-in, dashboard, profile, organisation) and 2 (code, branches, commits, compare, releases). */
import { ORG, OWNER, REPO, SLUG, api, check, clickOrReport, seeText, step, type Session } from '../lib.ts';

export async function accountFlow(s: Session, token: string) {
  const { page, rec } = s;
  await step(s, 'sign in', async () => {
    await s.page.goto(`${s.base}/#/signin`, { waitUntil: 'domcontentloaded' });
    await seeText(page, 'Sign in to GitVault');
    await rec.screenshot(page, 'signin');
    await s.signIn(token);
    check(!page.url().includes('/signin'), `still on the sign-in page: ${page.url()}`);
    await page.getByRole('heading', { name: 'Home', level: 1 }).waitFor();
  });

  await step(s, 'header avatar', async () => {
    const menu = page.getByRole('button', { name: 'Open user navigation menu' });
    await menu.waitFor();
    const img = menu.locator('img');
    const ok = await img.evaluate((i: HTMLImageElement) => i.complete && i.naturalWidth > 0);
    check(ok, `header avatar did not load (${await img.getAttribute('src')})`);
  });

  await step(s, 'user menu opens', async () => {
    const menu = page.getByRole('button', { name: 'Open user navigation menu' });
    await clickOrReport(s, menu, 'header user menu button');
    await seeText(page, OWNER);
    await rec.screenshot(page, 'user-menu', false);
    await page.keyboard.press('Escape');
  });

  await step(s, 'dashboard', async () => {
    await s.go('/');
    const top = page.getByRole('list', { name: 'Top repositories' });
    await top.getByRole('link', { name: SLUG }).waitFor();
    const prs = page.getByRole('list', { name: 'Pull requests' });
    const issues = page.getByRole('list', { name: 'Issues' });
    await page.getByRole('heading', { name: 'Pull requests', level: 2 }).waitFor();
    await issues.waitFor();
    // With no open pull request the card shows "No pull requests found" instead of a list.
    check((await prs.getByRole('listitem').count()) > 0 || (await s.mainText()).includes('No pull requests found'), 'pull request card shows neither a list nor its empty state');
    check((await issues.getByRole('listitem').count()) > 0, 'issue card is empty');
    const feed = page.getByRole('region', { name: 'Feed' });
    await feed.waitFor();
    const feedText = (await feed.textContent()) ?? '';
    if (/No activity yet/.test(feedText)) rec.note('dashboard feed shows "No activity yet" although the seed created issues, a pull request and a release (received_events is empty)');
    const explore = (await page.getByRole('complementary', { name: 'Explore' }).textContent()) ?? '';
    if (!explore.includes(REPO)) rec.note('dashboard Explore repositories lists nothing (public dev/hello not suggested)');
    await rec.screenshot(page, 'dashboard');
  });

  await step(s, 'profile overview', async () => {
    await s.go(`/${OWNER}`);
    await page.getByRole('heading', { name: OWNER, level: 1 }).waitFor();
    await page.getByRole('heading', { name: 'Popular repositories' }).waitFor();
    await page.getByRole('main').getByRole('link', { name: REPO, exact: true }).first().waitFor();
    await rec.screenshot(page, 'profile');
  });

  await step(s, 'profile repositories tab counter', async () => {
    await s.go(`/${OWNER}?tab=repositories`);
    const list = page.getByRole('list', { name: 'Repositories list' });
    await list.getByRole('link', { name: REPO, exact: true }).waitFor();
    const listed = await list.getByRole('heading', { level: 4 }).count();
    const tab = page.getByRole('link', { name: /^Repositories/ }).first();
    const counter = /\d+/.exec((await tab.textContent()) ?? '')?.[0] ?? '';
    await rec.screenshot(page, 'profile-repositories');
    check(counter === String(listed), `Repositories tab counter shows "${counter}" while ${listed} repositories are listed (GET /users/${OWNER} returns public_repos 0)`);
  });

  await step(s, 'organisation overview', async () => {
    await s.go(`/${ORG}`);
    await page.getByRole('heading', { name: ORG, level: 1 }).waitFor();
    await rec.screenshot(page, 'org');
    const tabs = await page.getByRole('link', { name: /^(Overview|Repositories|People|Teams)/ }).allTextContents();
    rec.note(`org page tabs: ${tabs.map((t) => t.trim()).join(', ') || 'none'}`);
  });

  await step(s, 'organisation people', async () => {
    await s.go(`/orgs/${ORG}/people`);
    await page.getByRole('heading', { name: 'People', level: 1 }).waitFor();
    await page.getByRole('main').getByRole('link', { name: OWNER, exact: true }).waitFor();
  });

  await step(s, 'organisation teams', async () => {
    await s.go(`/orgs/${ORG}/teams`);
    await page.getByRole('heading', { name: 'Teams', level: 1 }).waitFor();
    await seeText(page, 'Core');
    const teamLink = await page.getByRole('main').getByRole('link', { name: 'Core' }).count();
    if (!teamLink) rec.note('org Teams: team "Core" is plain text, no team page link (FEATURES: team pages next)');
  });

  await step(s, 'organisation repositories', async () => {
    await s.go(`/orgs/${ORG}/repositories`);
    await page.getByRole('heading', { name: 'Repositories list' }).waitFor();
    await rec.screenshot(page, 'org-repositories');
  });
}

export async function codeFlow(s: Session, token: string) {
  const { page, rec } = s;
  await s.signIn(token);
  let commitHref = '';

  await step(s, 'repository overview and file list', async () => {
    await s.go(`/${SLUG}`);
    await page.getByRole('heading', { name: REPO, level: 1 }).first().waitFor();
    const table = page.getByRole('table', { name: 'Folders and files' });
    await table.getByRole('link', { name: /README\.md/ }).waitFor();
    await page.getByRole('region', { name: 'README' }).getByRole('article').waitFor();
    commitHref = (await page.getByRole('link', { name: /^Commit [0-9a-f]{7}/ }).first().getAttribute('href')) ?? '';
    await rec.screenshot(page, 'repo-overview');
  });

  await step(s, 'repository tab bar', async () => {
    const nav = page.getByRole('navigation', { name: /Repository/ }).first();
    const tabs = (await nav.getByRole('link').allTextContents()).map((t) => t.replace(/\s+/g, ' ').trim());
    rec.note(`repository tabs: ${tabs.join(' | ')}`);
    check(tabs.some((t) => /^Issues/.test(t)) && tabs.some((t) => /^Pull requests/.test(t)), `tab bar lacks Issues / Pull requests: ${tabs.join(', ')}`);
  });

  await step(s, 'open a file', async () => {
    await page.getByRole('table', { name: 'Folders and files' }).getByRole('link', { name: /README\.md/ }).click();
    await s.settle();
    await page.getByRole('heading', { name: 'README.md', level: 1 }).waitFor();
    await page.getByRole('button', { name: 'Code', exact: true }).click();
    await seeText(page, 'Development sample repository');
    await rec.screenshot(page, 'blob');
  });

  await step(s, 'file tree side pane', async () => {
    const tree = page.getByRole('tree', { name: 'Files' });
    await tree.getByRole('treeitem', { name: 'README.md' }).waitFor();
  });

  await step(s, 'branch picker: switch to feature', async () => {
    await s.go(`/${SLUG}`);
    await page.getByRole('button', { name: /main branch/ }).click();
    const item = page.getByRole('menuitemradio', { name: 'feature' });
    await item.click();
    await s.settle();
    const byMouse = page.url().includes('/tree/feature');
    if (!byMouse) {
      await rec.screenshot(page, 'branch-picker-click-ignored');
      // Keyboard selection works; use it so the rest of the step still checks the feature tree.
      await item.focus();
      await page.keyboard.press('Enter');
      await s.settle();
    }
    check(page.url().includes('/tree/feature'), `URL did not switch to feature: ${page.url()}`);
    await page.getByRole('table', { name: 'Folders and files' }).getByRole('link', { name: /CONTRIBUTING\.md/ }).waitFor();
    await rec.screenshot(page, 'tree-feature');
    check(byMouse, 'mouse click on "feature" in the branch picker does nothing (menu stays open); only Enter on the focused item switches');
  });

  await step(s, 'branches page', async () => {
    await s.go(`/${SLUG}/branches`);
    await seeText(page, 'feature');
    await rec.screenshot(page, 'branches');
  });

  await step(s, 'commits list', async () => {
    await s.go(`/${SLUG}`);
    await page.getByRole('link', { name: /\d+ Commits?/ }).click();
    await s.settle();
    const text = await s.mainText();
    await rec.screenshot(page, 'commits');
    check(!/not available yet/i.test(text), `commit history shows "Not available yet" at ${s.rel(page.url())} (backend serves GET /repos/${SLUG}/commits)`);
    await seeText(page, 'Initial commit');
  });

  await step(s, 'commit detail', async () => {
    check(commitHref, 'no commit link on the overview');
    await s.go(commitHref.replace(/^#/, ''));
    const text = await s.mainText();
    await rec.screenshot(page, 'commit');
    check(!/not available yet/i.test(text), `commit page shows "Not available yet" at ${commitHref} (backend serves GET /repos/${SLUG}/commits/{sha})`);
  });

  await step(s, 'compare main...feature', async () => {
    await s.go(`/${SLUG}/compare/main...feature`);
    await page.getByRole('heading', { name: 'Comparing changes' }).waitFor();
    const cmp = await api<{ ahead_by: number }>(token, 'GET', `/repos/${SLUG}/compare/main...feature`);
    await rec.screenshot(page, 'compare');
    if (cmp.data.ahead_by === 0) {
      // After flow 4 merged feature into main there is nothing left to compare.
      await seeText(page, /There isn.t anything to compare/);
      await s.go(`/${SLUG}/compare/v0.1.0...main`);
    } else {
      await seeText(page, /Able to merge/);
    }
    await page.getByRole('region', { name: 'Files changed' }).waitFor();
    await seeText(page, 'CONTRIBUTING.md');
  });

  await step(s, 'releases list', async () => {
    await s.go(`/${SLUG}/releases`);
    await page.getByRole('region', { name: 'v0.1.0' }).waitFor();
    await seeText(page, 'The first development release.');
    await rec.screenshot(page, 'releases');
  });

  await step(s, 'release v0.1.0', async () => {
    const href = (await page.getByRole('heading', { name: 'v0.1.0' }).getByRole('link').getAttribute('href')) ?? '';
    if (!/releases\/tag/.test(href)) rec.note(`the v0.1.0 release title links to ${href}, not to a release page (legacy: /releases/tag/v0.1.0)`);
    await s.go(`/${SLUG}/releases/tag/v0.1.0`);
    await rec.screenshot(page, 'release-v0.1.0');
    const text = await s.mainText();
    check(!/not available yet|not found|doesn.t exist/i.test(text), `release page #/${SLUG}/releases/tag/v0.1.0: "${text.slice(0, 120)}" (backend serves GET /repos/${SLUG}/releases/tags/v0.1.0)`);
    check(/The first development release/.test(text), 'release page does not show the v0.1.0 notes');
  });

  await step(s, 'tags', async () => {
    await s.go(`/${SLUG}/refs`);
    await seeText(page, 'v0.1.0');
  });
}
