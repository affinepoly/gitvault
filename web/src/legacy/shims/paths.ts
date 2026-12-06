/**
 * Local stand-in for the legacy `@gitvault-ui/paths` builders used by the
 * dashboard, profile, organisation, notifications and search imports. They
 * return `href` values for the public hash URLs (`#/{owner}/{repo}/...`), so
 * plain anchors and Primer `Link href` work under the hash router. Use
 * `toRoute()` to get the router path for `<Link to>` / `navigate`.
 */
const enc = encodeURIComponent;
const q = (params: Record<string, string | number | undefined>) => {
  const s = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== '') s.set(k, String(v));
  const str = s.toString();
  return str ? `?${str}` : '';
};

export const toRoute = (href: string): string => (href.startsWith('#') ? href.slice(1) : href);

export const userPath = ({ login }: { login: string }) => `#/${enc(login)}`;
export const userTabPath = ({ login, tab }: { login: string; tab: 'repositories' | 'stars' | 'followers' | 'following' }) => `#/${enc(login)}${q({ tab })}`;
export const orgPath = ({ org }: { org: string }) => `#/orgs/${enc(org)}`;
export const orgReposPath = ({ org }: { org: string }) => `#/orgs/${enc(org)}/repositories`;
export const orgPeoplePath = ({ org }: { org: string }) => `#/orgs/${enc(org)}/people`;
export const orgTeamsPath = ({ org }: { org: string }) => `#/orgs/${enc(org)}/teams`;
export const teamPath = ({ org, slug }: { org: string; slug: string }) => `#/orgs/${enc(org)}/teams/${enc(slug)}`;

export const repositoryPath = ({ owner, repo }: { owner: string; repo: string }) => `#/${enc(owner)}/${enc(repo)}`;
export const repoIssuesPath = (owner: string, repo: string) => `${repositoryPath({ owner, repo })}/issues`;
export const repoPullRequestsPath = (owner: string, repo: string) => `${repositoryPath({ owner, repo })}/pulls`;
export const repoStargazersPath = (owner: string, repo: string) => `${repositoryPath({ owner, repo })}/stargazers`;
export const forksListPath = ({ owner, repo }: { owner: string; repo: string }) => `${repositoryPath({ owner, repo })}/forks`;
export const repoCommitActivityInsightsPath = ({ owner, repo }: { owner: string; repo: string }) => `${repositoryPath({ owner, repo })}/graphs/commit-activity`;
export const repositoryParticipationPath = ({ owner, repo }: { owner: string; repo: string }) => `${repositoryPath({ owner, repo })}/graphs/participation`;
export const issuePath = ({ owner, repo, number }: { owner: string; repo: string; number: number }) => `${repositoryPath({ owner, repo })}/issues/${number}`;
export const pullRequestPath = ({ owner, repo, number }: { owner: string; repo: string; number: number }) => `${repositoryPath({ owner, repo })}/pull/${number}`;
export const commitPath = ({ owner, repo, sha }: { owner: string; repo: string; sha: string }) => `${repositoryPath({ owner, repo })}/commit/${enc(sha)}`;
export const treePath = ({ owner, repo, ref }: { owner: string; repo: string; ref: string }) => `${repositoryPath({ owner, repo })}/tree/${ref.split('/').map(enc).join('/')}`;
export const releasePath = ({ owner, repo, tag }: { owner: string; repo: string; tag: string }) => `${repositoryPath({ owner, repo })}/releases/tag/${enc(tag)}`;
export const compareRefsPath = ({ owner, repo, base, head }: { owner: string; repo: string; base: string; head: string }) => `${repositoryPath({ owner, repo })}/compare/${enc(base)}...${enc(head)}`;
export const topicPath = ({ topicName }: { topicName: string }) => searchPath({ q: `topic:${topicName}`, type: 'repositories' });
export const orgTopicReposPath = ({ topic, org }: { topic: string; org: string }) => searchPath({ q: `topic:${topic} org:${org}`, type: 'repositories' });
export const newRepoPath = (_o: { org?: string } = {}) => '#/new';

export const searchPath = ({ q: query, type, p }: { q: string; type?: string; p?: number }) => `#/search${q({ q: query, type, p })}`;
export const notificationsPath = (params: { query?: string } = {}) => `#/notifications${q({ query: params.query })}`;
export const dashboardPath = () => '#/';
