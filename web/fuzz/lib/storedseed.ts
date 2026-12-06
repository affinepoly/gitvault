/**
 * Stored-content setup for the XSS oracles: writes injection payloads through the API into every
 * user-content field the server accepts (issue/PR titles and bodies, comments, labels, milestones,
 * releases, branch, autolinks, hooks, deploy keys, repository description/homepage, profile).
 * This is setup only; the fuzz modes then browse the pages where the content renders. Run it
 * against an isolated instance (`npm run fuzz -- --seed-content`).
 */
import { BASE, OWNER, REPO } from './config.ts';
import { PAYLOADS } from './payloads.ts';

const M = 'window.__fuzz_xss=1';
const XSS = PAYLOADS.filter((p) => p.kind === 'xss' || p.kind === 'hybrid').map((p) => p.text);

export async function seedContent(token: string): Promise<string[]> {
  const out: string[] = [];
  const call = async (method: string, p: string, body?: unknown) => {
    const res = await fetch(`${BASE}/api${p}`, {
      method,
      headers: { Authorization: `token ${token}`, Accept: 'application/json', ...(body ? { 'Content-Type': 'application/json' } : {}) },
      body: body ? JSON.stringify(body) : undefined,
    }).catch(() => null);
    const st = res?.status ?? 0;
    let data: unknown = null;
    try {
      data = res ? await res.json() : null;
    } catch {
      data = null;
    }
    out.push(`${method} ${p.replace(/\?.*/, '')} ${st}`);
    return { st, data: data as Record<string, unknown> | null };
  };
  const R = `/repos/${OWNER}/${REPO}`;
  const all = XSS.join('\n\n');
  // Repository and profile fields.
  await call('PATCH', R, { description: `<img src=x onerror="${M}"> desc`, homepage: `javascript:${M}` });
  await call('PATCH', '/user', { name: `<svg onload="${M}">`, bio: `<img src=x onerror="${M}">`, blog: `javascript:${M}`, company: `@<b>x</b>`, location: `"><img src=x onerror=${M}>` });
  // Labels and milestones.
  const labels: string[] = [];
  for (const [i, name] of [`<img src=x onerror="${M}">`, `"><svg onload=${M}>`, `javascript:${M}`, 'x'.repeat(200)].entries()) {
    const r = await call('POST', `${R}/labels`, { name, color: ['d73a4a', '0e8a16', 'fbca04', '5319e7'][i], description: XSS[i] ?? '' });
    if (r.st < 300) labels.push(name);
  }
  const ms = await call('POST', `${R}/milestones`, { title: `<img src=x onerror="${M}">`, description: all });
  const milestone = (ms.data?.number as number | undefined) ?? undefined;
  // Issues: one per payload in the title, everything in the body.
  let last = 0;
  for (const [i, t] of XSS.slice(0, 24).entries()) {
    const r = await call('POST', `${R}/issues`, { title: t.slice(0, 250), body: `${t}\n\n${XSS[(i + 7) % XSS.length]}`, labels: labels.slice(0, 2), ...(milestone ? { milestone } : {}) });
    last = (r.data?.number as number | undefined) ?? last;
    if (last) await call('POST', `${R}/issues/${last}/comments`, { body: XSS[(i + 3) % XSS.length] });
  }
  // Branch with an odd name, PR from it, release.
  const main = await call('GET', `${R}/git/ref/heads/main`);
  const sha = (main.data?.object as { sha?: string } | undefined)?.sha;
  if (sha) {
    for (const name of [`fuzz/<img src=x onerror=${M}>`, 'fuzz/"quote\'', 'fuzz/xss-safe']) await call('POST', `${R}/git/refs`, { ref: `refs/heads/${name}`, sha });
  }
  await call('POST', `${R}/pulls`, { title: `<img src=x onerror="${M}"> PR`, body: all, head: 'feature', base: 'main' });
  await call('POST', `${R}/releases`, { tag_name: 'v9.9.9-fuzz', name: `<svg onload="${M}">`, body: all });
  await call('POST', `${R}/autolinks`, { key_prefix: 'XSS-', url_template: `javascript:${M}//<num>`, is_alphanumeric: true });
  await call('POST', `${R}/autolinks`, { key_prefix: 'IMG-', url_template: `https://example.invalid/"><img src=x onerror=${M}>/<num>`, is_alphanumeric: true });
  await call('POST', `${R}/hooks`, { name: 'web', config: { url: `https://example.invalid/<img src=x onerror=${M}>`, content_type: 'json' }, events: ['push'] });
  await call('POST', `${R}/keys`, { title: `<img src=x onerror="${M}">`, key: 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl fuzz', read_only: true });
  return out;
}
