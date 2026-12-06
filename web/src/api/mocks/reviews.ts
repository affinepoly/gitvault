/**
 * Mock review comments and the pending review flow (VITE_GITVAULT_MOCK=1). The Rust crates
 * gitvault-api-review-comments and gitvault-api-pulls (reviews.rs) implement the REST routes but
 * gitvault-server does not mount them yet; resolving threads and adding to a pending review are
 * proposed endpoints (see src/api/review-comments.ts).
 *
 * Registered before the pull request mocks, so `POST …/pulls/{n}/reviews` here (which also starts
 * PENDING reviews) wins over the one in ./pulls. Reviews live in the pull request mock store, so
 * `GET …/pulls/{n}/reviews` (./pulls) lists the pending review too. Writes are made by the signed-in
 * mock user (`/user`).
 */
import { registerMockRoutes, type MockRoute } from '../../mock';
import { sUser, viewerLogin } from '../../mock/accounts-fixtures';
import { parsePatch } from '../../legacy/diff-lines/parse-patch';
import type { SimpleUser } from '../issues';
import type { Review } from '../pulls';
import type { DiffSide, ReviewComment } from '../review-comments';
import { API, USERS, WEB, ago } from './fixtures';
import { body, json, notFound, now, paginate } from './issues';
import { PULLS } from './pulls';

const R = String.raw`^/repos/([^/]+)/([^/]+)`;
const re = (s: string) => new RegExp(`${R}${s}$`);
const ME: SimpleUser = sUser(viewerLogin);
type MockPull = (typeof PULLS)[number];

/** Review comments by pull request number (pending ones included). */
export const reviewComments: Record<number, ReviewComment[]> = {};
let nextId = 9100;
let nextReviewId = 7600;

const find = (n: string | undefined) => PULLS.find((p) => p.pull.number === Number(n));
const all = (p: MockPull) => (reviewComments[p.pull.number] ??= []);
const reviewOf = (p: MockPull, id: number | null) => p.reviews.find((r) => r.id === id);
const isPending = (p: MockPull, c: ReviewComment) => reviewOf(p, c.pull_request_review_id)?.state === 'PENDING';

/** The patch rows of `path` up to (side, line): REST `position` and `diff_hunk`. */
function locate(p: MockPull, path: string, side: DiffSide, line: number): { position: number; diff_hunk: string } | null {
  const file = p.files.find((f) => f.filename === path);
  const rows = parsePatch(file?.patch);
  const i = rows.findIndex((r) => r.type !== 'HUNK' && (side === 'LEFT' ? r.left === line && r.type !== 'ADDITION' : r.right === line && r.type !== 'DELETION'));
  if (i < 0) return null;
  let h = i;
  while (h > 0 && rows[h]?.type !== 'HUNK') h--;
  return { position: rows[i]?.position ?? i, diff_hunk: rows.slice(h, i + 1).map((r) => r.text).join('\n') };
}

function makeReview(p: MockPull, user: SimpleUser, state: Review['state'], text: string, submittedHours?: number): Review {
  const id = nextReviewId++;
  return {
    id,
    node_id: `PRR_${id}`,
    user,
    body: text,
    state,
    html_url: `${WEB}/pull/${p.pull.number}#pullrequestreview-${id}`,
    pull_request_url: `${API}/pulls/${p.pull.number}`,
    author_association: user.login === USERS.affinepoly.login ? 'OWNER' : 'COLLABORATOR',
    ...(state === 'PENDING' ? {} : { submitted_at: submittedHours === undefined ? now() : ago(submittedHours) }),
    commit_id: p.pull.head.sha,
  };
}

interface NewComment {
  user: SimpleUser;
  reviewId: number;
  body: string;
  created?: string;
  path?: string;
  line?: number;
  side?: DiffSide;
  start_line?: number;
  start_side?: DiffSide;
  parent?: ReviewComment;
}

function addComment(p: MockPull, c: NewComment): ReviewComment | string {
  const parent = c.parent;
  const path = parent?.path ?? c.path ?? '';
  const side = parent?.side ?? c.side ?? 'RIGHT';
  const line = parent ? (parent.line ?? null) : (c.line ?? null);
  const at = parent ? { position: parent.position, diff_hunk: parent.diff_hunk } : line === null ? null : locate(p, path, side, line);
  if (!at) return `pull_request_review_thread.line must be part of the diff`;
  const id = nextId++;
  const created = c.created ?? now();
  const comment: ReviewComment = {
    id,
    node_id: `PRRC_${id}`,
    pull_request_review_id: c.reviewId,
    ...(parent ? { in_reply_to_id: parent.in_reply_to_id ?? parent.id } : {}),
    user: c.user,
    body: c.body,
    path,
    position: at.position,
    original_position: at.position,
    line,
    original_line: parent ? (parent.original_line ?? null) : line,
    start_line: parent ? (parent.start_line ?? null) : (c.start_line ?? null),
    original_start_line: parent ? (parent.original_start_line ?? null) : (c.start_line ?? null),
    side,
    start_side: parent ? (parent.start_side ?? null) : c.start_line ? (c.start_side ?? side) : null,
    subject_type: 'line',
    diff_hunk: at.diff_hunk,
    commit_id: p.pull.head.sha,
    original_commit_id: p.pull.head.sha,
    created_at: created,
    updated_at: created,
    html_url: `${WEB}/pull/${p.pull.number}#discussion_r${id}`,
    author_association: c.user.login === USERS.affinepoly.login ? 'OWNER' : 'COLLABORATOR',
    ...(parent?.resolved ? { resolved: true, resolved_by: parent.resolved_by ?? null } : {}),
  };
  all(p).push(comment);
  p.pull.review_comments = all(p).filter((x) => !isPending(p, x)).length;
  return comment;
}

const threadOf = (p: MockPull, c: ReviewComment) => {
  const root = c.in_reply_to_id ?? c.id;
  return all(p).filter((x) => x.id === root || x.in_reply_to_id === root);
};

const invalid = (message: string) => json({ message: 'Validation Failed', errors: [{ resource: 'PullRequestReviewComment', code: 'custom', message }] }, 422);
const pendingOf = (p: MockPull) => p.reviews.find((r) => r.state === 'PENDING' && r.user?.login === ME.login);
const findComment = (id: string | undefined) => {
  for (const p of PULLS) {
    const c = all(p).find((x) => x.id === Number(id));
    if (c) return { p, c };
  }
  return null;
};

function submit(p: MockPull, r: Review, event: string | undefined, text: string) {
  const state = event === 'APPROVE' ? 'APPROVED' : event === 'REQUEST_CHANGES' ? 'CHANGES_REQUESTED' : event === 'COMMENT' ? 'COMMENTED' : null;
  if (!state) return json({ message: 'Unprocessable Entity', errors: ['event must be one of APPROVE, REQUEST_CHANGES or COMMENT'] }, 422);
  if (p.pull.user?.login === ME.login && state !== 'COMMENTED')
    return json({ message: 'Unprocessable Entity', errors: [`Can not ${state === 'APPROVED' ? 'approve' : 'request changes on'} your own pull request`] }, 422);
  const hasComments = all(p).some((c) => c.pull_request_review_id === r.id);
  if (state === 'CHANGES_REQUESTED' && !text.trim()) return json({ message: 'Unprocessable Entity', errors: ['Review body is required to request changes'] }, 422);
  if (state === 'COMMENTED' && !text.trim() && !hasComments) return json({ message: 'Unprocessable Entity', errors: ['Review body or comments are required'] }, 422);
  Object.assign(r, { state, body: text, submitted_at: now(), commit_id: p.pull.head.sha });
  p.pull.requested_reviewers = p.pull.requested_reviewers.filter((u) => u.login !== ME.login);
  p.pull.review_comments = all(p).filter((x) => !isPending(p, x)).length;
  return json(r);
}

export const reviewMockRoutes: MockRoute[] = [
  {
    method: 'GET',
    path: re(String.raw`/pulls/(\d+)/comments`),
    handler: (m, url) => {
      const p = find(m[3]);
      return p ? paginate(all(p).filter((c) => !isPending(p, c)), url) : notFound();
    },
  },
  {
    method: 'POST',
    path: re(String.raw`/pulls/(\d+)/comments/(\d+)/replies`),
    handler: (m, _u, init) => {
      const p = find(m[3]);
      const parent = p && all(p).find((c) => c.id === Number(m[4]));
      if (!p || !parent) return json({ message: 'Parent comment not found' }, 404);
      const b = body<{ body?: string }>(init);
      if (!b.body?.trim()) return invalid('body is missing');
      const r = makeReview(p, ME, 'COMMENTED', '');
      p.reviews.push(r);
      const c = addComment(p, { user: ME, reviewId: r.id, body: b.body, parent });
      return typeof c === 'string' ? invalid(c) : json(c, 201);
    },
  },
  {
    method: 'POST',
    path: re(String.raw`/pulls/(\d+)/comments`),
    handler: (m, _u, init) => {
      const p = find(m[3]);
      if (!p) return notFound();
      const b = body<{ body?: string; path?: string; line?: number; side?: DiffSide; start_line?: number; start_side?: DiffSide; in_reply_to?: number; pull_request_review_id?: number }>(init);
      if (!b.body?.trim()) return invalid('body is missing');
      const parent = b.in_reply_to ? all(p).find((c) => c.id === b.in_reply_to) : undefined;
      if (b.in_reply_to && !parent) return json({ message: 'Validation Failed', errors: [{ resource: 'PullRequestReviewComment', field: 'in_reply_to', code: 'invalid' }] }, 422);
      let reviewId: number;
      if (b.pull_request_review_id !== undefined) {
        // Proposed: add to the viewer's pending review.
        const pending = pendingOf(p);
        if (!pending || pending.id !== b.pull_request_review_id) return invalid('pull_request_review_id is not your pending review');
        reviewId = pending.id;
      } else {
        if (pendingOf(p)) return json({ message: 'Unprocessable Entity', errors: ['User can only have one pending review per pull request'] }, 422);
        const r = makeReview(p, ME, 'COMMENTED', '');
        p.reviews.push(r);
        reviewId = r.id;
      }
      const c = addComment(p, { user: ME, reviewId, body: b.body, parent, path: b.path, line: b.line, side: b.side, start_line: b.start_line, start_side: b.start_side });
      return typeof c === 'string' ? invalid(c) : json(c, 201);
    },
  },
  {
    method: 'PATCH',
    path: re(String.raw`/pulls/comments/(\d+)`),
    handler: (m, _u, init) => {
      const f = findComment(m[3]);
      if (!f) return notFound();
      if (f.c.user?.login !== ME.login) return json({ message: 'Must have admin rights to Repository.' }, 403);
      Object.assign(f.c, { body: body<{ body?: string }>(init).body ?? f.c.body, updated_at: now() });
      return json(f.c);
    },
  },
  {
    method: 'DELETE',
    path: re(String.raw`/pulls/comments/(\d+)`),
    handler: (m) => {
      const f = findComment(m[3]);
      if (!f) return notFound();
      if (f.c.user?.login !== ME.login) return json({ message: 'Must have admin rights to Repository.' }, 403);
      const list = all(f.p);
      list.splice(list.indexOf(f.c), 1);
      // Replies to a deleted root move up to the next comment, like the legacy thread did.
      const next = list.find((x) => x.in_reply_to_id === f.c.id);
      if (next) {
        delete next.in_reply_to_id;
        for (const x of list) if (x.in_reply_to_id === f.c.id) x.in_reply_to_id = next.id;
      }
      return { status: 204 };
    },
  },
  {
    method: 'PUT',
    path: re(String.raw`/pulls/comments/(\d+)/resolution`),
    handler: (m) => {
      const f = findComment(m[3]);
      if (!f) return notFound();
      for (const c of threadOf(f.p, f.c)) Object.assign(c, { resolved: true, resolved_by: ME });
      return json({ resolved: true, resolved_by: ME });
    },
  },
  {
    method: 'DELETE',
    path: re(String.raw`/pulls/comments/(\d+)/resolution`),
    handler: (m) => {
      const f = findComment(m[3]);
      if (!f) return notFound();
      for (const c of threadOf(f.p, f.c)) Object.assign(c, { resolved: false, resolved_by: null });
      return { status: 204 };
    },
  },
  {
    method: 'POST',
    path: re(String.raw`/pulls/(\d+)/reviews`),
    handler: (m, _u, init) => {
      const p = find(m[3]);
      if (!p) return notFound();
      const b = body<{ event?: string; body?: string; comments?: Array<{ path: string; line: number; side?: DiffSide; start_line?: number; start_side?: DiffSide; body: string }> }>(init);
      if (pendingOf(p)) return json({ message: 'Unprocessable Entity', errors: ['User can only have one pending review per pull request'] }, 422);
      const r = makeReview(p, ME, 'PENDING', b.body ?? '');
      p.reviews.push(r);
      for (const c of b.comments ?? []) {
        const made = addComment(p, { user: ME, reviewId: r.id, ...c });
        if (typeof made === 'string') {
          p.reviews.splice(p.reviews.indexOf(r), 1);
          reviewComments[p.pull.number] = all(p).filter((x) => x.pull_request_review_id !== r.id);
          return invalid(made);
        }
      }
      if (!b.event) return json(r);
      const res = submit(p, r, b.event, b.body ?? '');
      if (res.status !== 200) {
        p.reviews.splice(p.reviews.indexOf(r), 1);
        reviewComments[p.pull.number] = all(p).filter((x) => x.pull_request_review_id !== r.id);
      }
      return res;
    },
  },
  {
    method: 'GET',
    path: re(String.raw`/pulls/(\d+)/reviews/(\d+)/comments`),
    handler: (m, url) => {
      const p = find(m[3]);
      const r = p && reviewOf(p, Number(m[4]));
      if (!p || !r || (r.state === 'PENDING' && r.user?.login !== ME.login)) return notFound();
      return paginate(all(p).filter((c) => c.pull_request_review_id === r.id), url);
    },
  },
  {
    method: 'POST',
    path: re(String.raw`/pulls/(\d+)/reviews/(\d+)/events`),
    handler: (m, _u, init) => {
      const p = find(m[3]);
      const r = p && reviewOf(p, Number(m[4]));
      if (!p || !r || r.user?.login !== ME.login) return notFound();
      if (r.state !== 'PENDING') return json({ message: 'Unprocessable Entity', errors: ['Can not submit a non-pending pull request review'] }, 422);
      const b = body<{ event?: string; body?: string }>(init);
      return submit(p, r, b.event, b.body ?? '');
    },
  },
  {
    method: 'DELETE',
    path: re(String.raw`/pulls/(\d+)/reviews/(\d+)`),
    handler: (m) => {
      const p = find(m[3]);
      const r = p && reviewOf(p, Number(m[4]));
      if (!p || !r || r.user?.login !== ME.login) return notFound();
      if (r.state !== 'PENDING') return json({ message: 'Can not delete a non-pending pull request review' }, 422);
      p.reviews.splice(p.reviews.indexOf(r), 1);
      reviewComments[p.pull.number] = all(p).filter((c) => c.pull_request_review_id !== r.id);
      return json(r);
    },
  },
];

/** Seed threads: an open thread with a reply, a resolved multi-line thread and an outdated one. */
function seed() {
  const { bart, dana, alice } = USERS;
  const p48 = find('48');
  const bartReview = p48?.reviews.find((r) => r.user?.login === bart.login && r.state === 'COMMENTED');
  if (p48 && bartReview) {
    const root = addComment(p48, {
      user: bart,
      reviewId: bartReview.id,
      created: ago(18),
      path: 'web/src/views/pulls/MergeBox.tsx',
      line: 6,
      side: 'RIGHT',
      body: '`unstable` (failing optional checks) should still be mergeable, legacy allowed it.',
    });
    if (typeof root !== 'string') {
      const replyReview = makeReview(p48, dana, 'COMMENTED', '', 17);
      p48.reviews.push(replyReview);
      addComment(p48, { user: dana, reviewId: replyReview.id, created: ago(17), body: 'Good catch. I will allow `unstable` in the next push.', parent: root });
    }
    const ranged = addComment(p48, {
      user: bart,
      reviewId: bartReview.id,
      created: ago(18),
      path: 'web/src/views/pulls/MergeChecks.tsx',
      start_line: 4,
      line: 6,
      side: 'RIGHT',
      start_side: 'RIGHT',
      body: 'Could the conflict section link to the compare view?',
    });
    if (typeof ranged !== 'string') Object.assign(ranged, { resolved: true, resolved_by: dana });
    const outdated = addComment(p48, {
      user: bart,
      reviewId: bartReview.id,
      created: ago(18),
      path: 'web/src/views/pulls/MergeBox.module.css',
      line: 8,
      side: 'RIGHT',
      body: 'Nit: `--borderColor-danger-emphasis` is quite loud here, maybe the muted variant?',
    });
    if (typeof outdated !== 'string') Object.assign(outdated, { position: null, line: null, original_position: outdated.position });
  }
  const p46 = find('46');
  const aliceReview = p46?.reviews.find((r) => r.user?.login === alice.login);
  if (p46 && aliceReview) {
    addComment(p46, {
      user: alice,
      reviewId: aliceReview.id,
      created: ago(10),
      path: 'crates/domain/gitvault-timeline/src/events.rs',
      line: 125,
      side: 'RIGHT',
      body: 'This falls back to the head sha for rebase merges too. Is that intended?',
    });
  }
}

export function registerReviewMocks(): void {
  seed();
  registerMockRoutes(reviewMockRoutes);
}
