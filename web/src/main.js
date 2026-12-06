// @ts-check
import { Client, ApiError, decodeBlob } from './api.js';
import { h, mount, errorBox } from './dom.js';
import { session } from './session.js';

const main = /** @type {HTMLElement} */ (document.getElementById('main'));
const rateEl = /** @type {HTMLElement} */ (document.getElementById('ratelimit'));
const topnav = /** @type {HTMLElement} */ (document.getElementById('topnav'));

/** @type {string} message shown on the sign-in screen after a 401 */
let authMessage = '';

const api = new Client({
  getToken: session.get,
  onRateLimit(r) {
    const reset = r.reset ? new Date(r.reset * 1000).toLocaleTimeString() : 'unknown';
    rateEl.textContent = `Rate limit${r.resource ? ` (${r.resource})` : ''}: ${r.remaining ?? '?'} of ${r.limit ?? '?'} remaining, ${r.used ?? '?'} used, resets ${reset}`;
  },
  onUnauthorized(e) {
    session.clear();
    authMessage = e.message;
    location.hash = '#/signin';
  },
});

/** Parse `#/a/b?x=1` into segments and params. */
function parseHash() {
  const raw = location.hash.replace(/^#/, '') || '/';
  const [path, query = ''] = raw.split('?', 2);
  return { parts: path.split('/').filter(Boolean).map(decodeURIComponent), params: new URLSearchParams(query) };
}

/** @param {string} path @param {Record<string,string|undefined>} [params] */
function link(path, params = {}) {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v) q.set(k, v);
  const s = q.toString();
  return `#${path}${s ? `?${s}` : ''}`;
}

function renderNav() {
  mount(topnav, session.get()
    ? h('button', { class: 'quiet', onclick: () => { session.clear(); location.hash = '#/signin'; } }, 'Sign out')
    : h('a', { href: '#/signin' }, 'Sign in'));
}

async function route() {
  renderNav();
  const { parts, params } = parseHash();
  main.focus({ preventScroll: true });
  try {
    if (parts[0] === 'signin') return signIn();
    if (parts[0] === 'repo' && parts[1]) return await repoPage(parts[1], parts[2] ?? 'code', params);
    return home();
  } catch (e) {
    mount(main, errorBox(e));
  }
}

function signIn() {
  document.title = 'Sign in · GitVault';
  const input = h('input', { id: 'token', type: 'password', autocomplete: 'off', required: true, 'aria-describedby': 'token-help' });
  const msg = authMessage;
  authMessage = '';
  mount(main,
    h('h1', {}, 'Sign in with a token'),
    msg ? h('div', { class: 'error', role: 'alert' }, `The server rejected the token: ${msg}`) : null,
    h('form', { class: 'stack', onsubmit: (/** @type {Event} */ ev) => {
      ev.preventDefault();
      session.set(/** @type {HTMLInputElement} */ (input).value.trim());
      location.hash = '#/';
    } },
      h('label', { for: 'token' }, 'Personal access token'),
      input,
      h('p', { id: 'token-help', class: 'muted' }, 'Kept in this tab only (sessionStorage) and sent as an Authorization header. Closing the tab forgets it.'),
      h('div', {}, h('button', { type: 'submit' }, 'Sign in'))));
  input.focus();
}

function home() {
  document.title = 'GitVault';
  const input = h('input', { id: 'repo-id', inputmode: 'numeric', pattern: '[0-9]+', required: true });
  mount(main,
    h('h1', {}, 'Open a repository'),
    session.get() ? null : h('p', { class: 'muted' }, h('a', { href: '#/signin' }, 'Sign in'), ' to see private repositories.'),
    h('form', { class: 'stack', onsubmit: (/** @type {Event} */ ev) => {
      ev.preventDefault();
      location.hash = `#/repo/${encodeURIComponent(/** @type {HTMLInputElement} */ (input).value.trim())}`;
    } },
      h('label', { for: 'repo-id' }, 'Repository id'),
      input,
      h('p', { class: 'muted' }, 'The API currently addresses repositories by numeric id (/repositories/{id}).'),
      h('div', {}, h('button', { type: 'submit' }, 'Open'))));
}

const TABS = [['code', 'Code'], ['branches', 'Branches'], ['refs', 'Refs'], ['compare', 'Compare'], ['releases', 'Releases']];

/** @param {string} id @param {string} tab @param {URLSearchParams} params */
async function repoPage(id, tab, params) {
  mount(main, h('p', { 'aria-busy': 'true' }, 'Loading repository…'));
  const repo = await api.repo(id);
  document.title = `${repo.full_name} · GitVault`;
  const body = h('section', { 'aria-live': 'polite' }, h('p', {}, 'Loading…'));
  mount(main,
    h('h1', {}, repo.full_name, ' ', h('span', { class: 'badge' }, repo.visibility ?? (repo.private ? 'private' : 'public'))),
    repo.description ? h('p', { class: 'muted' }, repo.description) : null,
    h('p', {}, 'Default branch: ', h('code', {}, repo.default_branch)),
    h('nav', { class: 'tabs', 'aria-label': 'Repository' },
      ...TABS.map(([k, label]) => h('a', { href: link(`/repo/${id}/${k}`), 'aria-current': k === tab ? 'page' : null }, label))),
    body);
  try {
    const views = { code: codeView, branches: branchesView, refs: refsView, compare: compareView, releases: releasesView };
    const view = views[/** @type {keyof typeof views} */ (tab)] ?? codeView;
    mount(body, ...(await view(id, repo, params)));
  } catch (e) {
    mount(body, errorBox(e));
  }
}

/** @typedef {import('./api.js').Repo} Repo */

/** @param {string} id @param {Repo} repo @param {URLSearchParams} params */
async function codeView(id, repo, params) {
  const ref = params.get('ref') || repo.default_branch;
  const path = (params.get('path') || '').split('/').filter(Boolean);
  const [branch, branches] = await Promise.all([api.branch(id, ref), api.branches(id)]);
  const picker = h('select', { id: 'ref-pick', onchange: (/** @type {Event} */ ev) => {
    location.hash = link(`/repo/${id}/code`, { ref: /** @type {HTMLSelectElement} */ (ev.target).value });
  } }, ...branches.map((b) => h('option', { value: b.name, selected: b.name === ref }, b.name)));

  // Walk the path from the commit's root tree through the git object endpoints.
  let tree = await api.tree(id, branch.commit.commit.tree.sha);
  /** @type {import('./api.js').TreeEntry|null} */
  let blobEntry = null;
  for (let i = 0; i < path.length; i++) {
    const entry = tree.tree.find((e) => e.path === path[i]);
    if (!entry) throw new ApiError(404, `No such path: ${path.slice(0, i + 1).join('/')}`, undefined);
    if (entry.type === 'tree') tree = await api.tree(id, entry.sha);
    else if (entry.type === 'blob' && i === path.length - 1) blobEntry = entry;
    else throw new ApiError(404, `Cannot open ${entry.type} at ${path.slice(0, i + 1).join('/')}`, undefined);
  }

  const crumbs = h('nav', { class: 'crumbs', 'aria-label': 'Path' },
    h('a', { href: link(`/repo/${id}/code`, { ref }) }, repo.name),
    ...path.flatMap((seg, i) => [' / ', i === path.length - 1
      ? h('span', { 'aria-current': 'page' }, seg)
      : h('a', { href: link(`/repo/${id}/code`, { ref, path: path.slice(0, i + 1).join('/') }) }, seg)]));
  const c = branch.commit;
  const head = h('div', { class: 'panel' }, h('div', { class: 'row' },
    h('span', { class: 'grow' }, c.commit.message.split('\n')[0]),
    h('span', { class: 'muted' }, c.commit.author.name),
    h('code', {}, c.sha.slice(0, 7))));
  const top = [h('div', { class: 'inline' }, h('div', {}, h('label', { for: 'ref-pick' }, 'Branch'), picker)), crumbs, head];

  if (blobEntry) {
    const blob = await api.blob(id, blobEntry.sha);
    const text = blob.encoding === 'base64' ? decodeBlob(blob.content) : blob.content;
    return [...top, h('h2', {}, `${path[path.length - 1]} `, h('span', { class: 'muted' }, `${blob.size} bytes`)),
      h('div', { class: 'panel' }, text === null
        ? h('p', { class: 'row' }, 'Binary file not shown.')
        : h('pre', { class: 'code', tabindex: '0', 'aria-label': 'File contents' }, text))];
  }
  const entries = [...tree.tree].sort((a, b) => (a.type === b.type ? a.path.localeCompare(b.path) : a.type === 'tree' ? -1 : 1));
  return [...top,
    tree.truncated ? h('p', { class: 'muted' }, 'This tree was truncated by the server.') : null,
    h('ul', { class: 'panel', role: 'list', style: 'list-style:none;padding:0;margin:1rem 0' },
      ...entries.map((e) => h('li', { class: 'row' },
        h('span', { class: 'badge', 'aria-label': e.type === 'tree' ? 'directory' : e.type }, e.type === 'tree' ? 'dir' : e.type === 'commit' ? 'sub' : 'file'),
        e.type === 'commit'
          ? h('span', { class: 'grow' }, e.path, ' ', h('code', {}, `@ ${e.sha.slice(0, 7)}`))
          : h('a', { class: 'grow', href: link(`/repo/${id}/code`, { ref, path: [...path, e.path].join('/') }) }, e.path),
        e.size != null ? h('span', { class: 'muted' }, `${e.size} B`) : null)))];
}

/** @param {string} id @param {Repo} repo */
async function branchesView(id, repo) {
  const branches = await api.branches(id);
  return [h('h2', {}, `Branches (${branches.length})`),
    h('ul', { class: 'panel', role: 'list', style: 'list-style:none;padding:0;margin:0' },
      ...branches.map((b) => h('li', { class: 'row' },
        h('a', { class: 'grow', href: link(`/repo/${id}/code`, { ref: b.name }) }, b.name),
        b.name === repo.default_branch ? h('span', { class: 'badge' }, 'default') : null,
        b.protected ? h('span', { class: 'badge' }, 'protected') : null,
        b.name !== repo.default_branch ? h('a', { href: link(`/repo/${id}/compare`, { base: repo.default_branch, head: b.name }) }, 'Compare') : null,
        h('code', {}, b.commit.sha.slice(0, 7)))))];
}

/** @param {string} id */
async function refsView(id) {
  const refs = await api.refs(id);
  return [h('h2', {}, `Refs (${refs.length})`),
    h('table', { class: 'panel', style: 'width:100%;border-collapse:collapse' },
      h('thead', {}, h('tr', {}, h('th', { scope: 'col', class: 'row', style: 'text-align:left' }, 'Ref'), h('th', { scope: 'col', style: 'text-align:left' }, 'Type'), h('th', { scope: 'col', style: 'text-align:left' }, 'Object'))),
      h('tbody', {}, ...refs.map((r) => h('tr', {},
        h('td', { class: 'row mono' }, r.ref), h('td', {}, r.object.type), h('td', {}, h('code', {}, r.object.sha.slice(0, 10)))))))];
}

/** @param {string} id @param {Repo} repo @param {URLSearchParams} params */
async function compareView(id, repo, params) {
  const base = params.get('base') || repo.default_branch;
  const head = params.get('head') || '';
  const branches = await api.branches(id);
  /** @param {string} name @param {string} value */
  const pick = (name, value) => h('select', { id: `cmp-${name}`, name }, ...branches.map((b) => h('option', { value: b.name, selected: b.name === value }, b.name)));
  const form = h('form', { class: 'inline', onsubmit: (/** @type {Event} */ ev) => {
    ev.preventDefault();
    const f = new FormData(/** @type {HTMLFormElement} */ (ev.target));
    location.hash = link(`/repo/${id}/compare`, { base: String(f.get('base')), head: String(f.get('head')) });
  } },
    h('div', {}, h('label', { for: 'cmp-base' }, 'Base'), pick('base', base)),
    h('div', {}, h('label', { for: 'cmp-head' }, 'Compare'), pick('head', head || (branches.find((b) => b.name !== base)?.name ?? base))),
    h('button', { type: 'submit' }, 'Compare'));
  if (!head) return [h('h2', {}, 'Compare branches'), form];

  const cmp = await api.compare(id, base, head);
  const files = cmp.files ?? [];
  return [h('h2', {}, 'Compare branches'), form,
    h('p', {}, h('strong', {}, head), ` is ${cmp.status}: ${cmp.ahead_by} ahead, ${cmp.behind_by} behind `, h('strong', {}, base), '.'),
    h('h2', {}, `Commits (${cmp.total_commits})`),
    h('ul', { class: 'panel', role: 'list', style: 'list-style:none;padding:0;margin:0' },
      ...(cmp.commits.length ? cmp.commits.map((c) => h('li', { class: 'row' },
        h('span', { class: 'grow' }, c.commit.message.split('\n')[0]),
        h('span', { class: 'muted' }, c.commit.author.name),
        h('code', {}, c.sha.slice(0, 7)))) : [h('li', { class: 'row muted' }, 'No commits.')])),
    h('h2', {}, `Files changed (${files.length})`),
    ...files.map((f) => h('details', { class: 'panel', style: 'margin-bottom:0.5rem' },
      h('summary', { class: 'row' }, h('span', { class: 'grow mono' }, f.previous_filename ? `${f.previous_filename} → ${f.filename}` : f.filename),
        h('span', { class: 'badge' }, f.status), h('span', { class: 'plus' }, `+${f.additions}`), h('span', { class: 'minus' }, `−${f.deletions}`)),
      f.patch
        ? h('pre', { class: 'code diff', tabindex: '0' }, ...f.patch.split('\n').map((l) => h('span', { class: l.startsWith('+') ? 'a' : l.startsWith('-') ? 'd' : null }, `${l}\n`)))
        : h('p', { class: 'row muted' }, 'No textual diff.')))];
}

/** @param {string} id */
async function releasesView(id) {
  const rels = await api.releases(id);
  if (!rels.length) return [h('h2', {}, 'Releases'), h('p', { class: 'muted' }, 'No releases yet.')];
  return [h('h2', {}, `Releases (${rels.length})`),
    ...rels.map((r) => h('article', { class: 'panel', style: 'margin-bottom:0.75rem' },
      h('div', { class: 'row' },
        h('h3', { class: 'grow', style: 'margin:0;font-size:1rem' }, r.name || r.tag_name),
        r.draft ? h('span', { class: 'badge' }, 'draft') : null,
        r.prerelease ? h('span', { class: 'badge' }, 'pre-release') : null,
        h('code', {}, r.tag_name)),
      h('div', { class: 'row muted' }, r.published_at ? `Published ${new Date(r.published_at).toLocaleString()}` : `Created ${new Date(r.created_at).toLocaleString()}`, ` · target ${r.target_commitish}`),
      r.body ? h('pre', { class: 'row', style: 'white-space:pre-wrap;font-family:inherit;margin:0' }, r.body) : null))];
}

window.addEventListener('hashchange', route);
route();
