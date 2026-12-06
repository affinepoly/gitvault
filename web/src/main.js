// @ts-check
import { Client, ApiError, decodeBlob } from './api.js';
import { h, mount, errorBox } from './dom.js';
import { session } from './session.js';
import { icon } from './icons.js';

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
      h('div', {}, h('button', { type: 'submit', class: 'btn-primary' }, 'Sign in'))));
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
      h('div', {}, h('button', { type: 'submit', class: 'btn-primary' }, 'Open'))));
}

/** @type {[string, string, import('./icons.js').IconName][]} */
const TABS = [['code', 'Code', 'code'], ['branches', 'Branches', 'git-branch'], ['refs', 'Refs', 'tag'], ['compare', 'Compare', 'git-compare'], ['releases', 'Releases', 'tag']];

/** @param {string} sha */
const shortSha = (sha) => h('span', { class: 'sha' }, sha.slice(0, 7));
/** @param {string} msg */
const firstLine = (msg) => msg.split('\n')[0];
/** @param {string} iso */
const day = (iso) => new Date(iso).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });

/**
 * Commit row in the legacy LatestCommit / commit list layout.
 * @param {import('./api.js').Commit} c
 * @param {string} [cls]
 */
function commitRow(c, cls = 'Box-row') {
  return h('li', { class: cls },
    icon('git-commit'),
    h('span', { class: 'author' }, c.commit.author.name),
    h('span', { class: 'grow truncate', title: firstLine(c.commit.message) }, firstLine(c.commit.message)),
    shortSha(c.sha),
    h('span', { class: 'muted hide-on-mobile' }, day(c.commit.author.date)));
}

/** @param {string} id @param {string} tab @param {URLSearchParams} params */
async function repoPage(id, tab, params) {
  mount(main, h('p', { 'aria-busy': 'true' }, 'Loading repository…'));
  const repo = await api.repo(id);
  document.title = `${repo.full_name} · GitVault`;
  const isPrivate = repo.private || repo.visibility === 'private';
  const visibility = repo.visibility ?? (repo.private ? 'private' : 'public');
  const [owner, ...rest] = repo.full_name.split('/');
  const body = h('section', { 'aria-live': 'polite' }, h('p', {}, 'Loading…'));
  mount(main,
    h('div', { class: 'repo-head' },
      h('h1', { class: 'repo-title' },
        icon(isPrivate ? 'lock' : 'repo'),
        rest.length ? h('span', {}, owner, ' / ') : null,
        h('strong', {}, rest.length ? rest.join('/') : repo.full_name),
        h('span', { class: 'Label' }, visibility.charAt(0).toUpperCase() + visibility.slice(1))),
      repo.description ? h('p', { class: 'repo-desc' }, repo.description) : null,
      h('nav', { class: 'UnderlineNav', 'aria-label': 'Repository' },
        ...TABS.map(([k, label, ic]) => h('a', { href: link(`/repo/${id}/${k}`), 'aria-current': k === tab ? 'page' : null }, icon(ic), label)))),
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

/**
 * Branch picker: a native select styled as the legacy ref-selector button.
 * @param {string} elId @param {string} name @param {import('./api.js').ShortBranch[]} branches @param {string} value
 * @param {(v: string) => void} [onPick]
 */
function branchSelect(elId, name, branches, value, onPick) {
  const names = branches.map((b) => b.name);
  if (value && !names.includes(value)) names.unshift(value);
  return h('span', { class: 'select-wrap' }, icon('git-branch'),
    h('select', { id: elId, name, onchange: onPick ? (/** @type {Event} */ ev) => onPick(/** @type {HTMLSelectElement} */ (ev.target).value) : null },
      ...names.map((n) => h('option', { value: n, selected: n === value }, n))));
}

/** @param {string} id @param {Repo} repo @param {URLSearchParams} params */
async function codeView(id, repo, params) {
  const ref = params.get('ref') || repo.default_branch;
  const path = (params.get('path') || '').split('/').filter(Boolean);
  const [branch, branches] = await Promise.all([api.branch(id, ref), api.branches(id)]);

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

  const crumbs = path.length ? h('nav', { class: 'crumbs', 'aria-label': 'Path' },
    h('a', { href: link(`/repo/${id}/code`, { ref }) }, repo.name),
    ...path.flatMap((seg, i) => [h('span', { class: 'sep', 'aria-hidden': 'true' }, '/'), i === path.length - 1
      ? h('span', { 'aria-current': 'page' }, seg)
      : h('a', { href: link(`/repo/${id}/code`, { ref, path: path.slice(0, i + 1).join('/') }) }, seg)])) : null;
  const toolbar = h('div', { class: 'toolbar' },
    h('label', { for: 'ref-pick', class: 'muted' }, 'Branch'),
    branchSelect('ref-pick', 'ref', branches, ref, (v) => { location.hash = link(`/repo/${id}/code`, { ref: v, path: path.join('/') || undefined }); }),
    h('a', { class: 'btn', href: link(`/repo/${id}/branches`) }, icon('git-branch'), `${branches.length} ${branches.length === 1 ? 'branch' : 'branches'}`),
    crumbs);
  const latest = commitRow(branch.commit, 'Box-header latest-commit');

  if (blobEntry) {
    const blob = await api.blob(id, blobEntry.sha);
    const text = blob.encoding === 'base64' ? decodeBlob(blob.content) : blob.content;
    const lines = text === null ? 0 : text.split('\n').length - (text.endsWith('\n') ? 1 : 0);
    return [toolbar,
      h('ul', { class: 'Box', role: 'list' }, latest),
      h('div', { class: 'Box' },
        h('div', { class: 'Box-header' }, icon('file'),
          h('h2', { class: 'grow file-name', style: 'margin:0' }, path[path.length - 1]),
          h('span', { class: 'blob-meta' }, text === null ? `${blob.size} bytes` : `${lines} lines · ${blob.size} bytes`)),
        text === null
          ? h('p', { class: 'blankslate' }, 'Binary file not shown.')
          : h('pre', { class: 'code', tabindex: '0', 'aria-label': 'File contents' }, text))];
  }
  const entries = [...tree.tree].sort((a, b) => (a.type === b.type ? a.path.localeCompare(b.path) : a.type === 'tree' ? -1 : 1));
  const parent = path.length ? h('li', { class: 'Box-row' }, icon('file-directory'),
    h('a', { class: 'grow', href: link(`/repo/${id}/code`, { ref, path: path.slice(0, -1).join('/') || undefined }), 'aria-label': 'Parent directory' }, '..')) : null;
  return [toolbar,
    tree.truncated ? h('p', { class: 'muted' }, 'This tree was truncated by the server.') : null,
    h('ul', { class: 'Box', role: 'list', 'aria-label': 'Files' },
      latest,
      parent,
      ...entries.map((e) => h('li', { class: 'Box-row' },
        e.type === 'tree' ? icon('file-directory', 'Directory') : e.type === 'commit' ? icon('file-submodule', 'Submodule') : icon('file', 'File'),
        e.type === 'commit'
          ? h('span', { class: 'grow' }, e.path, ' @ ', shortSha(e.sha))
          : h('a', { class: 'grow', href: link(`/repo/${id}/code`, { ref, path: [...path, e.path].join('/') }) }, e.path),
        e.size != null ? h('span', { class: 'muted' }, `${e.size} B`) : null)),
      entries.length ? null : h('li', { class: 'Box-row muted' }, 'This directory is empty.'))];
}

/** @param {string} id @param {Repo} repo */
async function branchesView(id, repo) {
  const branches = await api.branches(id);
  const sorted = [...branches].sort((a, b) => (a.name === repo.default_branch ? -1 : b.name === repo.default_branch ? 1 : a.name.localeCompare(b.name)));
  return [h('div', { class: 'ContentContainer' },
    h('div', { class: 'HeaderContainer' },
      h('h2', { class: 'Heading', style: 'margin:0' }, 'Branches'),
      h('span', { class: 'muted' }, `${branches.length} ${branches.length === 1 ? 'branch' : 'branches'}`)),
    h('div', { class: 'Box' },
      h('table', { class: 'BranchTable' },
        h('thead', {}, h('tr', {},
          h('th', { scope: 'col' }, 'Branch'),
          h('th', { scope: 'col', class: 'hide-on-mobile' }, 'Commit'),
          h('th', { scope: 'col' }, h('span', { class: 'skip' }, 'Actions')))),
        h('tbody', {}, ...sorted.map((b) => h('tr', {},
          h('td', {}, h('span', { class: 'branch-name' },
            h('a', { href: link(`/repo/${id}/code`, { ref: b.name }) }, b.name),
            b.name === repo.default_branch ? h('span', { class: 'Label Label--accent' }, 'Default') : null,
            b.protected ? h('span', { class: 'Label', title: 'Protected branch' }, icon('shield'), ' Protected') : null)),
          h('td', { class: 'hide-on-mobile' }, shortSha(b.commit.sha)),
          h('td', { class: 'actions' }, b.name !== repo.default_branch
            ? h('a', { class: 'btn', href: link(`/repo/${id}/compare`, { base: repo.default_branch, head: b.name }) }, icon('git-compare'), 'Compare')
            : null)))))))];
}

/** @param {string} id */
async function refsView(id) {
  const refs = await api.refs(id);
  return [h('h2', { class: 'Heading' }, `Refs (${refs.length})`),
    h('table', { class: 'Box' },
      h('thead', {}, h('tr', {}, h('th', { scope: 'col' }, 'Ref'), h('th', { scope: 'col' }, 'Type'), h('th', { scope: 'col' }, 'Object'))),
      h('tbody', {}, ...refs.map((r) => h('tr', {},
        h('td', { class: 'mono' }, r.ref), h('td', {}, r.object.type), h('td', {}, h('span', { class: 'sha' }, r.object.sha.slice(0, 10)))))))];
}

/** @param {string} line */
const diffClass = (line) => (line.startsWith('@@') ? 'hunk' : line.startsWith('+') ? 'a' : line.startsWith('-') ? 'd' : null);

/** @param {string} id @param {Repo} repo @param {URLSearchParams} params */
async function compareView(id, repo, params) {
  const base = params.get('base') || repo.default_branch;
  const head = params.get('head') || '';
  const branches = await api.branches(id);
  const form = h('form', { class: 'toolbar', 'aria-label': 'Choose branches', onsubmit: (/** @type {Event} */ ev) => {
    ev.preventDefault();
    const f = new FormData(/** @type {HTMLFormElement} */ (ev.target));
    location.hash = link(`/repo/${id}/compare`, { base: String(f.get('base')), head: String(f.get('head')) });
  } },
    h('label', { for: 'cmp-base', class: 'muted' }, 'base:'), branchSelect('cmp-base', 'base', branches, base),
    h('span', { class: 'muted', 'aria-hidden': 'true' }, '←'),
    h('label', { for: 'cmp-head', class: 'muted' }, 'compare:'), branchSelect('cmp-head', 'head', branches, head || (branches.find((b) => b.name !== base)?.name ?? base)),
    h('button', { type: 'submit', class: 'btn-primary' }, 'Compare'));
  const title = h('h2', { class: 'Heading' }, 'Comparing changes');
  if (!head) return [title, h('p', { class: 'muted' }, 'Choose two branches to see what changed.'), form];

  const cmp = await api.compare(id, base, head);
  const files = cmp.files ?? [];
  const adds = files.reduce((n, f) => n + f.additions, 0);
  const dels = files.reduce((n, f) => n + f.deletions, 0);
  return [title, form,
    h('div', { class: 'compare-summary', role: 'status' },
      icon('git-compare'),
      h('span', {}, h('strong', {}, head), ` is ${cmp.status}: ${cmp.ahead_by} ahead and ${cmp.behind_by} behind `, h('strong', {}, base), '.'),
      h('span', { class: 'muted' }, `${cmp.total_commits} commits · ${files.length} files changed`),
      h('span', { class: 'diffstat' }, h('span', { class: 'plus' }, `+${adds}`), ' ', h('span', { class: 'minus' }, `−${dels}`))),
    h('h2', {}, `Commits (${cmp.total_commits})`),
    h('ul', { class: 'Box', role: 'list' },
      ...(cmp.commits.length ? cmp.commits.map((c) => commitRow(c)) : [h('li', { class: 'Box-row muted' }, 'No commits.')])),
    h('h2', {}, `Files changed (${files.length})`),
    ...files.map((f) => h('details', { class: 'diff-file', open: files.length <= 20 },
      h('summary', { class: 'diff-file-header' },
        icon('chevron-right'),
        h('span', { class: 'file-path-section file-name' }, f.previous_filename ? `${f.previous_filename} → ${f.filename}` : f.filename),
        h('span', { class: 'Label' }, f.status),
        h('span', { class: 'diffstat' }, h('span', { class: 'plus' }, `+${f.additions}`), ' ', h('span', { class: 'minus' }, `−${f.deletions}`))),
      f.patch
        ? h('pre', { class: 'code diff', tabindex: '0', 'aria-label': `Diff of ${f.filename}` }, ...f.patch.split('\n').map((l) => h('span', { class: diffClass(l) }, l)))
        : h('p', { class: 'blankslate' }, 'No textual diff.')))];
}

/** @param {string} id */
async function releasesView(id) {
  const rels = await api.releases(id);
  const title = h('h2', { class: 'Heading' }, 'Releases');
  if (!rels.length) return [title, h('div', { class: 'Box blankslate' }, icon('tag'), h('p', {}, 'There aren’t any releases here yet.'))];
  // The newest published, non-draft, non-prerelease entry is labelled Latest.
  const latest = rels.find((r) => !r.draft && !r.prerelease);
  return [title,
    ...rels.map((r) => h('section', { class: 'release', 'aria-label': r.name || r.tag_name },
      h('div', { class: 'release-side' },
        h('span', { class: 'row' }, icon('history'), r.published_at ? day(r.published_at) : `Created ${day(r.created_at)}`),
        h('span', { class: 'row mono' }, icon('tag'), r.tag_name),
        h('span', { class: 'row mono' }, icon('git-commit'), r.target_commitish)),
      h('div', { class: 'release-card' },
        h('h3', { class: 'release-name' }, r.name || r.tag_name,
          r === latest ? h('span', { class: 'Label Label--success' }, 'Latest') : null,
          r.prerelease ? h('span', { class: 'Label Label--attention' }, 'Pre-release') : null,
          r.draft ? h('span', { class: 'Label' }, 'Draft') : null),
        r.body ? h('pre', { class: 'release-body' }, r.body) : h('p', { class: 'muted' }, 'No release notes.'))))];
}

window.addEventListener('hashchange', route);
route();
