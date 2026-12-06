import { repoPath, type RepoLoc } from '../../app/paths';

/** `#/{owner}/{repo}/projects` and below (router paths, without the `#`). */
export const projectsPath = (r: RepoLoc): string => `${repoPath(r)}/projects`;
export const projectPath = (r: RepoLoc, number: number, view?: number): string =>
  `${projectsPath(r)}/${number}${view !== undefined ? `/views/${view}` : ''}`;
