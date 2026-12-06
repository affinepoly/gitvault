/**
 * Router paths of the issue and pull request views, on the public URL scheme
 * (`/{owner}/{repo}/issues`, `/issues/{n}`, `/pulls`, `/pull/{n}[/{tab}]`).
 * Builders return router paths; `href()` adds the `#` for plain anchors
 * (Primer `Link`, list rows).
 */
const seg = encodeURIComponent;

function withQuery(path: string, q: Record<string, string | number | undefined>): string {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(q)) if (v !== undefined && v !== '') p.set(k, String(v));
  const s = p.toString();
  return s ? `${path}?${s}` : path;
}

export const repoHome = (owner: string, repo: string) => `/${seg(owner)}/${seg(repo)}`;

export const issuesPath = (owner: string, repo: string, q?: string, page?: number) =>
  withQuery(`${repoHome(owner, repo)}/issues`, { q, page: page && page > 1 ? page : undefined });
export const issuePath = (owner: string, repo: string, n: number) => `${repoHome(owner, repo)}/issues/${n}`;
export const newIssuePath = (owner: string, repo: string) => `${repoHome(owner, repo)}/issues/new`;
export const labelsPath = (owner: string, repo: string) => `${repoHome(owner, repo)}/labels`;
export const milestonesPath = (owner: string, repo: string) => `${repoHome(owner, repo)}/milestones`;

export type PullTab = 'conversation' | 'commits' | 'checks' | 'files';
export const pullsPath = (owner: string, repo: string, q?: string, page?: number) =>
  withQuery(`${repoHome(owner, repo)}/pulls`, { q, page: page && page > 1 ? page : undefined });
export const pullPath = (owner: string, repo: string, n: number, tab: PullTab = 'conversation') =>
  `${repoHome(owner, repo)}/pull/${n}${tab === 'conversation' ? '' : `/${tab}`}`;
/** New pull request composer, `pull/new?base=&head=`. */
export const newPullPath = (owner: string, repo: string, base?: string, head?: string) =>
  withQuery(`${repoHome(owner, repo)}/pull/new`, { base, head });
export const comparePath = (owner: string, repo: string, base?: string, head?: string) =>
  `${repoHome(owner, repo)}/compare${base && head ? `/${seg(base)}...${seg(head)}` : ''}`;
export const treePath = (owner: string, repo: string, ref: string) => `${repoHome(owner, repo)}/tree/${ref.split('/').map(seg).join('/')}`;
export const commitPath = (owner: string, repo: string, sha: string) => `${repoHome(owner, repo)}/commit/${sha}`;
export const userPath = (login: string) => `/${seg(login)}`;

/** `href` of a plain anchor for a router path (the same string since the app left hash routing). */
export const href = (path: string) => path;
