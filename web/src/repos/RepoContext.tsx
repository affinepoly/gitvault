import { createContext, use } from 'react';
import type { Repo } from '../api';
import type { RepoLoc } from '../app/paths';

/** The repository of the current `/{owner}/{repo}/...` route (legacy `useCurrentRepository`). */
export interface CurrentRepo {
  loc: RepoLoc;
  repo: Repo;
}

export const RepoCtx = createContext<CurrentRepo | null>(null);

export function useCurrentRepo(): CurrentRepo {
  const v = use(RepoCtx);
  if (!v) throw new Error('useCurrentRepo outside RepoLayout');
  return v;
}
