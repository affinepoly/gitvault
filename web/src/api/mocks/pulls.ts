/**
 * Mock pull requests (VITE_GITVAULT_MOCK=1 and unit tests): list, get, update, merge,
 * commits, files, reviews and review requests, shaped like
 * crates/api/gitvault-api-pulls/src/serial.rs. Each pull request is also an issue
 * (pushed into the issue mock store) so the conversation timeline, comments,
 * labels and assignees go through the issue routes, as they do on the backend.
 */
import type { MockRoute } from '../../mock';
import type { SimpleUser } from '../issues';
import type { MergeMethod, PullRequestFull, Review } from '../pulls';
import type { Commit, FileChange } from '../types';
import { API, LABELS, USERS, WEB, ago, makeEvent, makeIssue, timelineComment } from './fixtures';
import { VIEWER, body, issues, json, notFound, now, paginate, timelines } from './issues';

const R = String.raw`^/repos/([^/]+)/([^/]+)`;
const re = (s: string) => new RegExp(`${R}${s}$`);
const { affinepoly, alice, bart, dana, eli, bot } = USERS;

let shaSeed = 0x5eed;
/** Deterministic 40-hex sha. */
function sha(): string {
  let out = '';
  for (let i = 0; i < 5; i++) {
    shaSeed = (shaSeed * 1103515245 + 12345) >>> 0;
    out += shaSeed.toString(16).padStart(8, '0');
  }
  return out;
}

function commit(u: SimpleUser, hours: number, message: string, parent: string): Commit {
  const id = sha();
  const who = { name: u.login, email: `${u.login}@users.noreply.gitvault.local`, date: ago(hours) };
  return {
    sha: id,
    node_id: `C_${id}`,
    commit: { author: who, committer: who, message, tree: { sha: sha(), url: '' }, url: `${API}/git/commits/${id}`, comment_count: 0 },
    url: `${API}/commits/${id}`,
    html_url: `${WEB}/commit/${id}`,
    parents: [{ sha: parent, url: `${API}/commits/${parent}`, html_url: `${WEB}/commit/${parent}` }],
    author: { login: u.login, avatar_url: u.avatar_url },
    committer: { login: u.login, avatar_url: u.avatar_url },
  };
}

function file(filename: string, status: string, patch: string, previous?: string): FileChange {
  const lines = patch.split('\n');
  const additions = lines.filter((l) => l.startsWith('+')).length;
  const deletions = lines.filter((l) => l.startsWith('-')).length;
  return { sha: sha(), filename, status, additions, deletions, changes: additions + deletions, patch, ...(previous ? { previous_filename: previous } : {}) };
}

const review = (id: number, u: SimpleUser, state: Review['state'], hours: number, text: string, commitId: string, number: number): Review => ({
  id,
  node_id: `PRR_${id}`,
  user: u,
  body: text,
  state,
  html_url: `${WEB}/pull/${number}#pullrequestreview-${id}`,
  pull_request_url: `${API}/pulls/${number}`,
  author_association: u.login === affinepoly.login ? 'OWNER' : 'COLLABORATOR',
  submitted_at: ago(hours),
  commit_id: commitId,
});

interface PullSeed {
  number: number;
  title: string;
  user: SimpleUser;
  head: string;
  base?: string;
  labels?: string[];
  assignees?: SimpleUser[];
  milestone?: number;
  age: number;
  updated?: number;
  state?: 'open' | 'closed';
  merged?: boolean;
  draft?: boolean;
  body?: string;
  mergeable_state?: string;
  requested?: SimpleUser[];
  commits: Array<[SimpleUser, number, string]>;
  files: FileChange[];
  reviews?: Array<[SimpleUser, Review['state'], number, string]>;
  comments?: Array<[SimpleUser, number, string]>;
}

interface MockPull {
  pull: PullRequestFull;
  commits: Commit[];
  files: FileChange[];
  reviews: Review[];
}

const BASE_SHA = '6dcb09b5b57875f334f61aebed695e2e4193db5e';
let reviewId = 7000;
let commentId = 800;

const PATCH_MERGEBOX = `@@ -1,12 +1,18 @@
 import {Box} from '@primer/react'
-import {MergeButton} from './MergeButton'
+import {MergeButton, type MergeMethod} from './MergeButton'
+import {MergeChecks} from './MergeChecks'

 export function MergeBox({pull}: Props) {
-  const canMerge = pull.mergeable
+  const canMerge = pull.mergeable && pull.mergeable_state === 'clean'
+  const [method, setMethod] = useState<MergeMethod>('merge')
   return (
     <Box className={styles.mergeBox}>
+      <MergeChecks pull={pull} />
       <MergeButton
         disabled={!canMerge}
-        onMerge={() => merge(pull)}
+        method={method}
+        onMethodChange={setMethod}
+        onMerge={() => merge(pull, method)}
       />
     </Box>
   )
@@ -40,7 +46,9 @@ function merge(pull: Pull) {
   return fetch(pull.url + '/merge', {
     method: 'PUT',
-    body: JSON.stringify({}),
+    body: JSON.stringify({
+      merge_method: method,
+    }),
   })
 }`;

const PATCH_CHECKS = `@@ -0,0 +1,14 @@
+import {CheckIcon, XIcon} from '@primer/octicons-react'
+
+export function MergeChecks({pull}: Props) {
+  if (pull.mergeable_state === 'dirty') {
+    return <Section icon={XIcon} title="This branch has conflicts that must be resolved" />
+  }
+  return (
+    <Section
+      icon={CheckIcon}
+      title="No conflicts with base branch"
+      description="Merging can be performed automatically."
+    />
+  )
+}`;

const PATCH_CSS = `@@ -3,6 +3,10 @@
   border: var(--borderWidth-thin) solid var(--borderColor-default);
   border-radius: var(--borderRadius-medium);
 }
+
+.mergeBox:has(.danger) {
+  border-color: var(--borderColor-danger-emphasis);
+}

 .heading {
   font-weight: var(--base-text-weight-semibold);`;

const PATCH_SERIALIZER = `@@ -118,9 +118,13 @@ fn merged_event(pull: &PullRequest) -> Event {
     Event {
         event: "merged",
-        commit_id: Some(pull.head.sha.clone()),
+        // Legacy \`commit_id_for\`: the merge (or squash) commit, not the head.
+        commit_id: pull
+            .merged
+            .as_ref()
+            .map(|m| m.merge_commit_sha.clone())
+            .or_else(|| Some(pull.head.sha.clone())),
         actor: pull.merged_by,
         created_at: pull.merged_at,
     }
 }`;

const PATCH_TEST = `@@ -210,4 +210,18 @@ async fn timeline_lists_merge() {
     assert_eq!(events[0]["event"], "merged");
 }
+
+#[tokio::test]
+async fn squash_merge_event_points_at_squash_commit() {
+    let (app, repo) = fixture().await;
+    let pull = app.open_pull(&repo, "feature/x").await;
+    let merged = app.merge(&repo, pull, MergeMethod::Squash).await;
+    let events = app.timeline(&repo, pull).await;
+    let merged_event = events.iter().find(|e| e["event"] == "merged").unwrap();
+    assert_eq!(merged_event["commit_id"], merged.sha);
+}`;

const PATCH_HEADERS = `@@ -55,6 +55,9 @@ pub fn not_modified(etag: &str, rate: &RateLimit) -> Response {
     let mut res = StatusCode::NOT_MODIFIED.into_response();
     res.headers_mut().insert(ETAG, etag.parse().unwrap());
+    for (name, value) in rate.headers() {
+        res.headers_mut().insert(name, value);
+    }
     res
 }`;

const PATCH_VITE = `@@ -12,7 +12,7 @@
   "devDependencies": {
     "@types/react": "^19.2.0",
     "typescript": "^6.0.2",
-    "vite": "^8.3.0",
+    "vite": "^8.4.1",
     "vitest": "^5.1.2"
   }
 }`;

const PATCH_DIFFLINES = `@@ -0,0 +1,9 @@
+export function DiffLines({patch}: {patch: string}) {
+  const lines = parsePatch(patch)
+  return (
+    <table className={styles.diffTable}>
+      {/* TODO: hunk headers, expanders */}
+      <tbody>{lines.map(line => <DiffLine key={line.key} line={line} />)}</tbody>
+    </table>
+  )
+}`;

const SEEDS: PullSeed[] = [
  {
    number: 48,
    title: 'Port the pull request merge box',
    user: dana,
    head: 'dana/mergebox',
    labels: ['enhancement', 'area: web'],
    assignees: [dana],
    milestone: 1,
    age: 30,
    updated: 1,
    requested: [alice],
    body: 'Ports the legacy merge box: merge method selection, the conflict and review sections, and the merged state.\n\nCloses #41.\n\n- [x] Merge, squash and rebase\n- [x] Conflict section\n- [ ] Auto-merge (needs backend support)',
    commits: [
      [dana, 29, 'Add MergeChecks section'],
      [dana, 20, 'Choose the merge method in the merge button'],
      [dana, 3, 'Highlight the merge box border on conflicts'],
    ],
    files: [
      file('web/src/views/pulls/MergeBox.tsx', 'modified', PATCH_MERGEBOX),
      file('web/src/views/pulls/MergeChecks.tsx', 'added', PATCH_CHECKS),
      file('web/src/views/pulls/MergeBox.module.css', 'modified', PATCH_CSS),
    ],
    reviews: [
      [bart, 'COMMENTED', 18, 'Looks good so far. Could the conflict section link to the compare view?'],
      [bart, 'APPROVED', 2, 'Thanks, LGTM.'],
    ],
    comments: [[dana, 17, 'Good idea, done in the last commit.']],
    mergeable_state: 'clean',
  },
  {
    number: 47,
    title: 'Diff line view for Files changed',
    user: eli,
    head: 'eli/diff-lines',
    labels: ['area: web'],
    age: 26,
    updated: 5,
    draft: true,
    body: 'First pass at the diff table. Not ready yet: hunk expanders are missing.',
    commits: [[eli, 25, 'WIP: diff table']],
    files: [file('web/src/legacy/diff-lines/DiffLines.tsx', 'added', PATCH_DIFFLINES)],
    mergeable_state: 'draft',
  },
  {
    number: 46,
    title: 'Point the squash merge timeline event at the squash commit',
    user: bart,
    head: 'bkowalski/fix-merged-event',
    labels: ['bug', 'area: api'],
    assignees: [bart],
    milestone: 1,
    age: 20,
    updated: 4,
    requested: [affinepoly],
    body: 'Fixes #42.\n\nThe `merged` event now uses the merge (or squash) commit when there is one, like legacy `commit_id_for`.',
    commits: [
      [bart, 19, 'Use the merge commit for the merged event'],
      [bart, 6, 'Add a regression test for squash merges'],
    ],
    files: [
      file('crates/domain/gitvault-timeline/src/events.rs', 'modified', PATCH_SERIALIZER),
      file('crates/api/gitvault-api-timeline/tests/timeline.rs', 'modified', PATCH_TEST),
    ],
    reviews: [[alice, 'CHANGES_REQUESTED', 10, 'Please add a test for the squash case before we merge.']],
    comments: [[bart, 5, 'Added the test in the second commit, @alice-chen can you take another look?']],
    mergeable_state: 'blocked',
  },
  {
    number: 45,
    title: 'Send rate limit headers on 304 responses',
    user: bart,
    head: 'bkowalski/304-rate-limit',
    labels: ['bug', 'area: api'],
    age: 110,
    updated: 90,
    state: 'closed',
    merged: true,
    body: 'Fixes #39.',
    commits: [[bart, 109, 'Copy rate limit headers onto 304 responses']],
    files: [file('crates/api/gitvault-api/src/conditional.rs', 'modified', PATCH_HEADERS)],
    reviews: [[affinepoly, 'APPROVED', 95, '']],
    mergeable_state: 'unknown',
  },
  {
    number: 44,
    title: 'Experiment: serve the timeline from GraphQL',
    user: alice,
    head: 'alice/graphql-timeline',
    labels: ['enhancement', 'wontfix'],
    age: 300,
    updated: 250,
    state: 'closed',
    body: 'Spike, not meant to be merged.',
    commits: [[alice, 299, 'Spike: GraphQL timeline resolver']],
    files: [file('crates/api/gitvault-api-timeline/src/graphql.rs', 'added', '@@ -0,0 +1,3 @@\n+// Spike only.\n+pub fn resolve() {}\n+')],
    mergeable_state: 'unknown',
  },
  {
    number: 43,
    title: 'Bump vite from 8.3.0 to 8.4.1',
    user: bot,
    head: 'deps/vite-8.4.1',
    labels: ['dependencies'],
    age: 8,
    updated: 8,
    body: 'Bumps [vite](https://vite.dev) from 8.3.0 to 8.4.1.',
    commits: [[bot, 8, 'Bump vite from 8.3.0 to 8.4.1']],
    files: [file('web/package.json', 'modified', PATCH_VITE)],
    mergeable_state: 'clean',
  },
];

function side(ref: string, s: string, u: SimpleUser) {
  return { label: `${u.login}:${ref}`, ref, sha: s, user: u, repo: { id: 1, name: 'gitvault', full_name: 'affinepoly/gitvault', owner: affinepoly } };
}

function build(s: PullSeed): MockPull {
  let parent = BASE_SHA;
  const commits = s.commits.map(([u, h, m]) => {
    const c = commit(u, h, m, parent);
    parent = c.sha;
    return c;
  });
  const headSha = parent;
  const reviews = (s.reviews ?? []).map(([u, st, h, t]) => review(reviewId++, u, st, h, t, headSha, s.number));
  const state = s.state ?? 'open';
  const updated = s.updated ?? s.age / 3;
  const mergedAt = s.merged ? ago(updated + 0.1) : null;
  const files = s.files;
  const pull: PullRequestFull = {
    url: `${API}/pulls/${s.number}`,
    id: 5000 + s.number,
    node_id: `PR_${5000 + s.number}`,
    html_url: `${WEB}/pull/${s.number}`,
    diff_url: `${WEB}/pull/${s.number}.diff`,
    patch_url: `${WEB}/pull/${s.number}.patch`,
    issue_url: `${API}/issues/${s.number}`,
    number: s.number,
    state,
    locked: false,
    title: s.title,
    user: s.user,
    body: s.body ?? null,
    created_at: ago(s.age),
    updated_at: ago(updated),
    closed_at: state === 'closed' ? ago(updated + 0.1) : null,
    merged_at: mergedAt,
    merge_commit_sha: s.merged ? sha() : null,
    assignees: [],
    requested_reviewers: s.requested ?? [],
    requested_teams: [],
    labels: [],
    milestone: null,
    draft: s.draft ?? false,
    head: side(s.head, headSha, s.user),
    base: side(s.base ?? 'main', BASE_SHA, affinepoly),
    author_association: s.user.login === affinepoly.login ? 'OWNER' : 'COLLABORATOR',
    auto_merge: null,
    assignee: null,
    active_lock_reason: null,
    merged: !!s.merged,
    mergeable: state === 'open' ? s.mergeable_state !== 'dirty' : null,
    rebaseable: state === 'open' ? s.mergeable_state !== 'dirty' : null,
    mergeable_state: s.mergeable_state ?? 'clean',
    merged_by: s.merged ? affinepoly : null,
    comments: s.comments?.length ?? 0,
    review_comments: 0,
    maintainer_can_modify: true,
    commits: commits.length,
    additions: files.reduce((n, f) => n + f.additions, 0),
    deletions: files.reduce((n, f) => n + f.deletions, 0),
    changed_files: files.length,
  };
  // The issue side of the pull request (labels, assignees, comments, timeline).
  const issue = makeIssue({
    number: s.number,
    title: s.title,
    user: s.user,
    labels: s.labels,
    state,
    assignees: s.assignees,
    milestone: s.milestone,
    comments: s.comments?.length ?? 0,
    age: s.age,
    updated: s.updated,
    body: s.body,
    pr: true,
    merged: s.merged,
    draft: s.draft,
  });
  issue.state_reason = state === 'closed' && !s.merged ? null : issue.state_reason;
  issues.push(issue);
  issues.sort((a, b) => b.number - a.number);
  const tl = (timelines[s.number] ??= []);
  for (const l of s.labels ?? []) {
    const label = LABELS.find((x) => x.name === l);
    if (label) tl.push(makeEvent('labeled', s.user, s.age - 0.01, { label: { name: label.name, color: label.color } }));
  }
  for (const u of s.requested ?? []) tl.push(makeEvent('review_requested', s.user, s.age - 0.02, { review_requester: s.user, requested_reviewer: u }));
  for (const [u, h, t] of s.comments ?? []) tl.push(timelineComment(s.number, commentId++, u, h, t));
  if (s.merged) {
    tl.push(makeEvent('merged', affinepoly, updated + 0.1, { commit_id: pull.merge_commit_sha, commit_url: `${API}/commits/${pull.merge_commit_sha}` }));
    tl.push(makeEvent('head_ref_deleted', s.user, updated));
  } else if (state === 'closed') {
    tl.push(makeEvent('closed', s.user, updated + 0.1, { state_reason: null }));
  }
  tl.sort((a, b) => Date.parse(a.created_at) - Date.parse(b.created_at));
  return { pull, commits, files, reviews };
}

export const PULLS: MockPull[] = SEEDS.map(build);

const find = (n: string) => PULLS.find((p) => p.pull.number === Number(n));
const issueOf = (n: number) => issues.find((i) => i.number === n);

/** The list shape (`full: false`). */
function listBody(p: PullRequestFull) {
  const { merged: _m, mergeable: _a, rebaseable: _r, mergeable_state: _s, merged_by: _b, comments: _c, review_comments: _rc, maintainer_can_modify: _mm, commits: _cm, additions: _ad, deletions: _de, changed_files: _cf, ...rest } = p;
  return rest;
}

export const pullMockRoutes: MockRoute[] = [
  {
    method: 'GET',
    path: re('/pulls'),
    handler: (_m, url) => {
      const q = url.searchParams;
      const state = q.get('state') ?? 'open';
      let rows = PULLS.map((p) => p.pull).filter((p) => state === 'all' || p.state === state);
      const sort = q.get('sort') ?? 'created';
      const asc = q.get('direction') ? q.get('direction') === 'asc' : false;
      const key = (p: PullRequestFull) => Date.parse((sort === 'updated' ? p.updated_at : p.created_at) ?? '');
      rows = rows.sort((a, b) => (asc ? key(a) - key(b) : key(b) - key(a)));
      return paginate(rows.map(listBody), url);
    },
  },
  {
    method: 'POST',
    path: re('/pulls'),
    handler: (_m, _u, init) => {
      const b = body<{ title?: string; head?: string; base?: string; body?: string; draft?: boolean }>(init);
      if (!b.title || !b.head || !b.base)
        return json({ message: 'Validation Failed', errors: [{ resource: 'PullRequest', field: b.title ? 'head' : 'title', code: 'missing_field' }] }, 422);
      if (b.head === b.base) return json({ message: 'Validation Failed', errors: [{ resource: 'PullRequest', code: 'custom', message: `No commits between ${b.base} and ${b.head}` }] }, 422);
      const number = Math.max(...issues.map((i) => i.number), 100) + 1;
      const mp = build({
        number,
        title: b.title,
        user: VIEWER,
        head: b.head,
        base: b.base,
        age: 0,
        body: b.body,
        draft: b.draft,
        commits: [[VIEWER, 0.5, `Update ${b.head}`]],
        files: [file('README.md', 'modified', '@@ -1,3 +1,4 @@\n # GitVault\n \n+A self-hosted Git forge.\n Self-hosted.')],
      });
      PULLS.unshift(mp);
      return json(mp.pull, 201);
    },
  },
  { method: 'GET', path: re(String.raw`/pulls/(\d+)`), handler: (m) => (find(m[3] ?? '') ? json(find(m[3] ?? '')?.pull) : notFound()) },
  {
    method: 'PATCH',
    path: re(String.raw`/pulls/(\d+)`),
    handler: (m, _u, init) => {
      const p = find(m[3] ?? '');
      if (!p) return notFound();
      const b = body<{ title?: string; body?: string; state?: 'open' | 'closed' }>(init);
      const issue = issueOf(p.pull.number);
      const tl = (timelines[p.pull.number] ??= []);
      if (b.title !== undefined && b.title !== p.pull.title) {
        tl.push(makeEvent('renamed', VIEWER, 0, { rename: { from: p.pull.title, to: b.title } }));
        p.pull.title = b.title;
        if (issue) issue.title = b.title;
      }
      if (b.body !== undefined) {
        p.pull.body = b.body;
        if (issue) issue.body = b.body;
      }
      if (b.state && b.state !== p.pull.state && !p.pull.merged) {
        p.pull.state = b.state;
        p.pull.closed_at = b.state === 'closed' ? now() : null;
        if (issue) {
          issue.state = b.state;
          issue.closed_at = p.pull.closed_at;
        }
        tl.push(makeEvent(b.state === 'closed' ? 'closed' : 'reopened', VIEWER, 0, { state_reason: null }));
      }
      p.pull.updated_at = now();
      return json(p.pull);
    },
  },
  {
    method: 'GET',
    path: re(String.raw`/pulls/(\d+)/merge`),
    handler: (m) => (find(m[3] ?? '')?.pull.merged ? { status: 204 } : notFound()),
  },
  {
    method: 'PUT',
    path: re(String.raw`/pulls/(\d+)/merge`),
    handler: (m, _u, init) => {
      const p = find(m[3] ?? '');
      if (!p) return notFound();
      const pull = p.pull;
      if (pull.merged) return json({ sha: pull.merge_commit_sha, merged: true, message: 'Pull Request successfully merged' });
      if (pull.state !== 'open') return json({ message: 'Pull Request is not mergeable', documentation_url: 'https://docs.gitvault.com/rest', status: '405' }, 405);
      if (pull.draft) return json({ message: 'Pull Request is still a draft', documentation_url: 'https://docs.gitvault.com/rest', status: '405' }, 405);
      if (pull.mergeable_state === 'dirty') return json({ message: 'Merge conflict', status: '405' }, 405);
      const method = body<{ merge_method?: MergeMethod }>(init).merge_method ?? 'merge';
      const merged = sha();
      Object.assign(pull, { merged: true, merged_by: VIEWER, merged_at: now(), closed_at: now(), state: 'closed', merge_commit_sha: merged, mergeable: null, mergeable_state: 'unknown' });
      const issue = issueOf(pull.number);
      if (issue) {
        issue.state = 'closed';
        issue.closed_at = now();
        if (issue.pull_request) issue.pull_request.merged_at = now();
      }
      const tl = (timelines[pull.number] ??= []);
      tl.push(makeEvent('merged', VIEWER, 0, { commit_id: merged, commit_url: `${API}/commits/${merged}`, merge_method: method }));
      return json({ sha: merged, merged: true, message: 'Pull Request successfully merged' });
    },
  },
  { method: 'GET', path: re(String.raw`/pulls/(\d+)/commits`), handler: (m, url) => (find(m[3] ?? '') ? json(sliceNoLink(find(m[3] ?? '')?.commits ?? [], url)) : notFound()) },
  { method: 'GET', path: re(String.raw`/pulls/(\d+)/files`), handler: (m, url) => (find(m[3] ?? '') ? paginate(find(m[3] ?? '')?.files ?? [], url) : notFound()) },
  { method: 'GET', path: re(String.raw`/pulls/(\d+)/reviews`), handler: (m, url) => (find(m[3] ?? '') ? paginate(find(m[3] ?? '')?.reviews ?? [], url) : notFound()) },
  {
    method: 'POST',
    path: re(String.raw`/pulls/(\d+)/reviews`),
    handler: (m, _u, init) => {
      const p = find(m[3] ?? '');
      if (!p) return notFound();
      const b = body<{ event?: string; body?: string }>(init);
      if (p.pull.user?.login === VIEWER.login && b.event !== 'COMMENT')
        return json({ message: 'Unprocessable Entity', errors: [`Can not ${b.event === 'APPROVE' ? 'approve' : 'request changes on'} your own pull request`] }, 422);
      const state = b.event === 'APPROVE' ? 'APPROVED' : b.event === 'REQUEST_CHANGES' ? 'CHANGES_REQUESTED' : 'COMMENTED';
      if (state !== 'APPROVED' && !b.body?.trim()) return json({ message: 'Unprocessable Entity', errors: ['Review body is required'] }, 422);
      const r = review(reviewId++, VIEWER, state, 0, b.body ?? '', p.pull.head.sha, p.pull.number);
      p.reviews.push(r);
      p.pull.requested_reviewers = p.pull.requested_reviewers.filter((u) => u.login !== VIEWER.login);
      return json(r);
    },
  },
  {
    method: 'POST',
    path: re(String.raw`/pulls/(\d+)/requested_reviewers`),
    handler: (m, _u, init) => {
      const p = find(m[3] ?? '');
      if (!p) return notFound();
      const logins = body<{ reviewers?: string[] }>(init).reviewers ?? [];
      const tl = (timelines[p.pull.number] ??= []);
      for (const u of Object.values(USERS).filter((x) => logins.includes(x.login))) {
        if (p.pull.requested_reviewers.some((x) => x.login === u.login)) continue;
        p.pull.requested_reviewers.push(u);
        tl.push(makeEvent('review_requested', VIEWER, 0, { review_requester: VIEWER, requested_reviewer: u }));
      }
      return json(listBody(p.pull), 201);
    },
  },
  {
    method: 'DELETE',
    path: re(String.raw`/pulls/(\d+)/requested_reviewers`),
    handler: (m, _u, init) => {
      const p = find(m[3] ?? '');
      if (!p) return notFound();
      const logins = body<{ reviewers?: string[] }>(init).reviewers ?? [];
      const tl = (timelines[p.pull.number] ??= []);
      for (const u of p.pull.requested_reviewers.filter((x) => logins.includes(x.login)))
        tl.push(makeEvent('review_request_removed', VIEWER, 0, { review_requester: VIEWER, requested_reviewer: u }));
      p.pull.requested_reviewers = p.pull.requested_reviewers.filter((x) => !logins.includes(x.login));
      return json(listBody(p.pull));
    },
  },
];

/**
 * Branches, tags and comparisons for the pull request composer: `main` plus the head branch of
 * every mock pull request; comparing `main...head` returns that pull request's commits and files.
 */
export const compareMockRoutes: MockRoute[] = [
  {
    method: 'GET',
    path: re('/branches'),
    handler: (_m, url) =>
      paginate(
        [{ name: 'main', commit: { sha: BASE_SHA, url: `${API}/commits/${BASE_SHA}` }, protected: true }, ...PULLS.filter((p) => !p.pull.merged).map((p) => ({ name: p.pull.head.ref, commit: { sha: p.pull.head.sha, url: `${API}/commits/${p.pull.head.sha}` }, protected: false }))],
        url,
        100,
      ),
  },
  { method: 'GET', path: re(String.raw`/git/matching-refs/tags`), handler: () => json([]) },
  {
    method: 'GET',
    path: re(String.raw`/compare/(.+)\.\.\.(.+)`),
    handler: (m) => {
      const head = decodeURIComponent(m[4] ?? '');
      const p = PULLS.find((x) => x.pull.head.ref === head);
      const commits = p?.commits ?? [];
      const baseCommit = commit(affinepoly, 400, 'Initial commit', BASE_SHA);
      return json({
        status: commits.length ? 'ahead' : 'identical',
        ahead_by: commits.length,
        behind_by: 0,
        total_commits: commits.length,
        base_commit: baseCommit,
        merge_base_commit: baseCommit,
        commits,
        files: p?.files ?? [],
      });
    },
  },
];

/** Legacy pulls/list-commits sets no collection size: a plain page slice without `Link`. */
function sliceNoLink<T>(items: T[], url: URL): T[] {
  const perPage = Math.min(250, Math.max(1, Number(url.searchParams.get('per_page') ?? 30) || 30));
  const page = Math.max(1, Number(url.searchParams.get('page') ?? 1) || 1);
  return items.slice((page - 1) * perPage, page * perPage);
}
