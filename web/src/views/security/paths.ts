/** In-app paths of the Security tab (hash routes under `/{owner}/{repo}/security`). */
import { blobPath, commitPath, repoPath, type RepoLoc } from '../../app/paths';

export const securityPath = (r: RepoLoc, sub = ''): string => `${repoPath(r)}/security${sub ? `/${sub}` : ''}`;
export const withQuery = (path: string, q: string | undefined): string => (q ? `${path}?q=${encodeURIComponent(q)}` : path);

export const policyPath = (r: RepoLoc) => securityPath(r, 'policy');
export const advisoriesPath = (r: RepoLoc, state?: string) => `${securityPath(r, 'advisories')}${state ? `?state=${encodeURIComponent(state)}` : ''}`;
export const advisoryPath = (r: RepoLoc, ghsa: string) => securityPath(r, `advisories/${encodeURIComponent(ghsa)}`);
export const dependabotListPath = (r: RepoLoc, q?: string) => withQuery(securityPath(r, 'dependabot'), q);
export const dependabotAlertPath = (r: RepoLoc, n: number) => securityPath(r, `dependabot/${n}`);
export const codeScanningListPath = (r: RepoLoc, q?: string) => withQuery(securityPath(r, 'code-scanning'), q);
export const codeScanningAlertPath = (r: RepoLoc, n: number) => securityPath(r, `code-scanning/${n}`);
export const secretScanningListPath = (r: RepoLoc, q?: string) => withQuery(securityPath(r, 'secret-scanning'), q);
export const secretScanningAlertPath = (r: RepoLoc, n: number) => securityPath(r, `secret-scanning/${n}`);

/** `refs/heads/main` → `main`. */
export const shortRef = (ref: string): string => ref.replace(/^refs\/(heads|tags)\//, '');

export { blobPath, commitPath };
