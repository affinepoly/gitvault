// Local stand-in for /work/frontend/packages/dependabot-alert-list/paths.ts: in-app list paths with `?q=`.
import type { DependabotAlertListRepository, DependabotAlertState } from './types';

export function dependabotAlertListPath({ repository, queryString, state }: { repository: DependabotAlertListRepository; queryString?: string; state?: DependabotAlertState }) {
  const q = queryString ?? (state ? `is:${state}` : '');
  return q ? `${repository.listPath}?q=${encodeURIComponent(q)}` : repository.listPath;
}
