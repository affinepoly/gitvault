/** Flows 7 (search) and 8 (notifications and the backend-limited repository tabs). */
import { OWNER, SLUG, api, check, seeText, step, type Session } from '../lib.ts';

export async function searchFlow(s: Session, token: string) {
  const { page, rec } = s;
  await s.signIn(token);

  await step(s, 'global search from the header', async () => {
    await s.go('/');
    const button = page.getByRole('button', { name: /Open quick search dialog/ });
    const bb = await button.boundingBox();
    const hit = bb
      ? await page.evaluate(([x, y]) => {
          const e = document.elementFromPoint(x!, y!);
          return e && !e.closest('button[aria-haspopup="dialog"]') ? `${e.tagName.toLowerCase()} "${(e.textContent ?? '').trim().slice(0, 60)}"` : '';
        }, [bb.x + bb.width / 2, bb.y + bb.height / 2])
      : '';
    let clicked = true;
    await button.click({ timeout: 3000 }).catch(() => (clicked = false));
    if (!clicked) {
      await rec.screenshot(page, 'search-button-covered');
      await page.keyboard.press('/');
    }
    const box = page.getByRole('dialog', { name: 'Search' }).getByRole('textbox');
    await box.fill('contributing');
    await box.press('Enter');
    await s.settle();
    check(/\/search\?/.test(page.url()), `Enter in the quick search did not open the search page: ${s.rel(page.url())}`);
    await rec.screenshot(page, 'search-global');
    check(clicked, `the header search button on the dashboard cannot be clicked: ${hit || 'another element'} from <main> covers it (the "/" shortcut works)`);
  });

  await step(s, 'search "contributing": type counts', async () => {
    await s.go('/search?q=contributing');
    const filters = page.getByRole('complementary', { name: 'Filter by' });
    const issues = (await filters.getByRole('link', { name: /^Issues/ }).textContent()) ?? '';
    const pulls = (await filters.getByRole('link', { name: /^Pull requests/ }).textContent()) ?? '';
    const code = (await filters.getByRole('link', { name: /^Code/ }).textContent()) ?? '';
    rec.note(`search "contributing" counts: ${[code, issues, pulls].map((t) => t.replace(/\s+/g, ' ').trim()).join(', ')}`);
    check(/\(([1-9]\d*)\)/.test(issues), `Issues count is 0 for "contributing" (issue #2 "Add a contributing guide" exists): ${issues}`);
    check(/\(([1-9]\d*)\)/.test(pulls), `Pull requests count is 0 for "contributing": ${pulls}`);
    if (/\(0\)/.test(code)) rec.note('code search for "contributing" finds nothing although CONTRIBUTING.md exists (GET /search/code -> 404, FEATURES: needs backend)');
  });

  await step(s, 'search "contributing": issues results', async () => {
    await page.getByRole('complementary', { name: 'Filter by' }).getByRole('link', { name: /^Issues/ }).click();
    await s.settle();
    await page.getByRole('link', { name: /Add a\s*contributing\s*guide/ }).first().waitFor();
    await rec.screenshot(page, 'search-issues');
  });

  await step(s, 'search "contributing": pull request results', async () => {
    await page.getByRole('complementary', { name: 'Filter by' }).getByRole('link', { name: /^Pull requests/ }).click();
    await s.settle();
    await page.getByRole('link', { name: /Add a\s*contributing\s*guide/ }).first().waitFor();
  });

  await step(s, 'issue search with qualifiers', async () => {
    const q = `repo:${SLUG} is:issue is:open label:bug author:${OWNER}`;
    await s.go(`/search?q=${encodeURIComponent(q)}&type=issues`);
    const expected = (await api<{ total_count: number }>(token, 'GET', `/search/issues?q=${encodeURIComponent(q)}`)).data.total_count;
    const heading = (await page.getByRole('heading', { name: /\d+ results?/ }).first().textContent()) ?? '';
    const shown = Number(/(\d+) result/.exec(heading)?.[1] ?? NaN);
    await rec.screenshot(page, 'search-qualifiers');
    check(shown === expected, `"${q}" shows ${shown} results, API total_count ${expected}`);
    check(expected > 0, `"${q}" finds nothing (issue #1 has label bug)`);
  });

  await step(s, 'repository issue search with qualifiers', async () => {
    await s.go(`/${SLUG}/issues`);
    const box = page.getByRole('textbox', { name: 'Search Issues' });
    await box.fill('is:issue is:closed sort:created-asc');
    await box.press('Enter');
    // Wait for the closed results (or the empty state) instead of counting the open list that is
    // still shown while the search loads.
    await page.waitForURL(/is(%3A|:)closed/);
    await s.settle();
    await page.getByRole('tab', { name: /Closed/ }).or(page.getByRole('link', { name: /Closed/ })).first().waitFor();
    await page.getByRole('list', { name: 'Search results' }).or(page.getByText('No results')).first().waitFor();
    const items = await page.getByRole('list', { name: 'Search results' }).getByRole('heading', { level: 3 }).count();
    const expected = (await api<unknown[]>(token, 'GET', `/repos/${SLUG}/issues?state=closed&per_page=100`)).data.filter((i) => !(i as { pull_request?: unknown }).pull_request).length;
    check(items === Math.min(expected, 25), `closed issue search lists ${items}, API has ${expected} closed issues`);
  });
}

/** Repository tabs: the page route, and API endpoints that back it (to compare with what the UI shows). */
const TABS: { name: string; route: string; endpoints: string[] }[] = [
  { name: 'Actions', route: 'actions', endpoints: ['actions/runs', 'actions/workflows'] },
  { name: 'Projects', route: 'projects', endpoints: ['projectsV2', 'projects'] },
  { name: 'Wiki', route: 'wiki', endpoints: ['wiki', 'wiki/pages'] },
  { name: 'Security', route: 'security', endpoints: ['dependabot/alerts', 'code-scanning/alerts', 'secret-scanning/alerts', 'security-advisories'] },
  { name: 'Insights: Pulse', route: 'pulse', endpoints: ['commits', 'stats/participation'] },
  { name: 'Insights: Contributors', route: 'graphs/contributors', endpoints: ['stats/contributors'] },
  { name: 'Insights: Traffic', route: 'graphs/traffic', endpoints: ['traffic/views'] },
  { name: 'Insights: Commits', route: 'graphs/commit-activity', endpoints: ['stats/commit_activity'] },
  { name: 'Insights: Code frequency', route: 'graphs/code-frequency', endpoints: ['stats/code_frequency'] },
  { name: 'Insights: Dependency graph', route: 'network/dependencies', endpoints: ['dependency-graph/sbom'] },
  { name: 'Insights: Network', route: 'network', endpoints: ['branches'] },
  { name: 'Insights: Forks', route: 'forks', endpoints: ['forks'] },
];

export async function tabsFlow(s: Session, token: string) {
  const { page, rec } = s;
  await s.signIn(token);

  await step(s, 'notifications page', async () => {
    await s.go('/notifications');
    const api200 = await api<unknown[]>(token, 'GET', '/notifications?all=true');
    await rec.screenshot(page, 'notifications');
    const text = await s.mainText();
    check(api200.status === 200, `GET /notifications -> ${api200.status}`);
    check(!/not available yet/i.test(text), 'Notifications: "not available yet"');
    rec.note(`notifications: API returns ${Array.isArray(api200.data) ? api200.data.length : '?'} threads; page: "${text.slice(0, 120)}"`);
  });

  for (const t of TABS) {
    await step(s, `tab ${t.name}`, async () => {
      s.expect4xx = [/./];
      await s.go(`/${SLUG}/${t.route}`);
      await rec.screenshot(page, `tab-${t.route}`);
      const text = await s.mainText();
      const unavailable = /not available yet/i.test(text);
      const statuses: string[] = [];
      let served = false;
      for (const e of t.endpoints) {
        const r = await api(token, 'GET', `/repos/${SLUG}/${e}`);
        statuses.push(`${e} ${r.status}`);
        if (r.status === 200) served = true;
      }
      const verdict = unavailable ? (served ? 'MISMATCH: UI says not available but the backend serves data' : 'not available (backend 404, consistent)') : served ? 'renders, backend serves data' : 'renders although the backend 404s (empty state or mock)';
      rec.note(`tab ${t.name}: ${verdict} [${statuses.join(', ')}]`);
      check(!(unavailable && served), `${t.name}: UI shows "not available yet" while the backend serves ${statuses.join(', ')}`);
      check(!(await s.crashed()), `${t.name}: page crashed`);
    });
  }

  await step(s, 'repository Activity link', async () => {
    s.expect4xx = [/./];
    await s.go(`/${SLUG}/activity`);
    const text = await s.mainText();
    const ev = await api(token, 'GET', `/repos/${SLUG}/events`);
    rec.note(`/${SLUG}/activity: ${/not available yet/i.test(text) ? '"Not available yet"' : 'renders'}; GET /repos/${SLUG}/events -> ${ev.status} ${Array.isArray(ev.data) ? `(${ev.data.length} events)` : ''}`);
    check(!/not available yet/i.test(text) || ev.status !== 200, `Activity page "Not available yet" although GET /repos/${SLUG}/events -> 200`);
    await seeText(page, /./);
  });
}
