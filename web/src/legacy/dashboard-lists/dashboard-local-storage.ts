// Legacy source: packages/dashboard-lists/utils/dashboard-local-storage.ts (ported). Same keys and
// 90-day TTL; the react-query invalidation is replaced by a small subscription used by
// `useDashboardStorage`.
import { useSyncExternalStore } from 'react';
import safeStorage from '../shims/safe-storage';
import { MaxAgeQualifier, QueryQualifier, RESULT_COUNTS } from './types';

const listeners = new Set<() => void>();
let version = 0;
const notify = () => {
  version++;
  for (const l of listeners) l();
};

class DashboardLocalStorage {
  #NINETY_DAYS_IN_MS = 1000 * 60 * 60 * 24 * 90;
  #PR_QUALIFIERS = 'DASHBOARD_PULL_REQUEST_QUERY_QUALIFIERS_KEY';
  #PR_COUNT = 'DASHBOARD_PULL_REQUEST_RESULT_COUNT_KEY';
  #PR_MAX_AGE = 'DASHBOARD_PULL_REQUEST_MAX_AGE_KEY';
  #ISSUE_QUALIFIERS = 'DASHBOARD_ISSUE_QUERY_QUALIFIERS_KEY';
  #ISSUE_COUNT = 'DASHBOARD_ISSUE_RESULT_COUNT_KEY';
  #ISSUE_MAX_AGE = 'DASHBOARD_ISSUE_MAX_AGE_KEY';

  #localStorage = safeStorage('localStorage', { throwQuotaErrorsOnSet: false, ttl: this.#NINETY_DAYS_IN_MS });

  #qualifiers(key: string): QueryQualifier[] | null {
    const value = this.#localStorage.getItem(key);
    if (!value) return null;
    try {
      const parsed = JSON.parse(value) as QueryQualifier[];
      return parsed.filter((q) => (Object.values(QueryQualifier) as string[]).includes(q));
    } catch {
      return null;
    }
  }
  #maxAge(key: string): MaxAgeQualifier | null {
    const value = this.#localStorage.getItem(key);
    return value && (Object.values(MaxAgeQualifier) as string[]).includes(value) ? (value as MaxAgeQualifier) : null;
  }
  #count(key: string): number | null {
    const value = this.#localStorage.getItem(key);
    if (!value) return null;
    const count = parseInt(value, 10);
    return RESULT_COUNTS.includes(count) ? count : null;
  }
  #set(key: string, value: string) {
    this.#localStorage.setItem(key, value);
    notify();
  }

  getPullRequestQueryQualifiers = () => this.#qualifiers(this.#PR_QUALIFIERS);
  setPullRequestQueryQualifiers = (q: QueryQualifier[]) => this.#set(this.#PR_QUALIFIERS, JSON.stringify(q));
  getPullRequestResultCount = () => this.#count(this.#PR_COUNT);
  setPullRequestResultCount = (n: number) => this.#set(this.#PR_COUNT, String(n));
  getPullRequestMaxAgeQualifier = () => this.#maxAge(this.#PR_MAX_AGE);
  setPullRequestMaxAgeQualifier = (q: MaxAgeQualifier) => this.#set(this.#PR_MAX_AGE, q);
  getIssueQueryQualifiers = () => this.#qualifiers(this.#ISSUE_QUALIFIERS);
  setIssueQueryQualifiers = (q: QueryQualifier[]) => this.#set(this.#ISSUE_QUALIFIERS, JSON.stringify(q));
  getIssueResultCount = () => this.#count(this.#ISSUE_COUNT);
  setIssueResultCount = (n: number) => this.#set(this.#ISSUE_COUNT, String(n));
  getIssueMaxAgeQualifier = () => this.#maxAge(this.#ISSUE_MAX_AGE);
  setIssueMaxAgeQualifier = (q: MaxAgeQualifier) => this.#set(this.#ISSUE_MAX_AGE, q);
}

export const dashboardLocalStorage = new DashboardLocalStorage();

function read() {
  return {
    pullRequestQueryQualifiers: dashboardLocalStorage.getPullRequestQueryQualifiers(),
    pullRequestResultCount: dashboardLocalStorage.getPullRequestResultCount(),
    pullRequestMaxAgeQualifier: dashboardLocalStorage.getPullRequestMaxAgeQualifier(),
    issueQueryQualifiers: dashboardLocalStorage.getIssueQueryQualifiers(),
    issueResultCount: dashboardLocalStorage.getIssueResultCount(),
    issueMaxAgeQualifier: dashboardLocalStorage.getIssueMaxAgeQualifier(),
  };
}

let cache = { version: -1, data: read() };
const snapshot = () => {
  if (cache.version !== version) cache = { version, data: read() };
  return cache.data;
};
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => listeners.delete(l);
};

/** Same `{data}` shape as the legacy react-query hook. */
export const useDashboardStorage = () => ({ data: useSyncExternalStore(subscribe, snapshot) });
