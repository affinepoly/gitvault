// Legacy source: packages/dashboard-lists/types.ts and constants.ts (ported). The typebox
// validators for the react-query persister are dropped; agent qualifiers are out of scope.

export interface DashboardIssue {
  author: string;
  id: number;
  title: string;
  number: number;
  permalink: string;
  commentCount: number;
  createdAt: string;
  updatedAt: string;
  repository: { id: number; isPrivate: boolean; name: string; ownerLogin: string };
  readByCurrentUser: boolean;
}

export interface DashboardPullRequest {
  author: string;
  id: number;
  title: string;
  number: number;
  permalink: string;
  commentCount: number;
  updatedAt: string;
  createdAt: string;
  repoNameWithOwner: { ownerLogin: string; name: string };
  isDraft: boolean;
  inMergeQueue: boolean;
  readByCurrentUser: boolean;
}

export type MenuItem<TQualifier extends QueryQualifier> = { label: string; value: TQualifier };
export type MaxAgeMenuItem<TQualifier extends MaxAgeQualifier> = { label: string; value: TQualifier };

export const QueryQualifier = {
  Authored: 'author',
  Mentions: 'mentions',
  ReviewRequested: 'review-requested',
  ReviewedBy: 'reviewed-by',
  Assigned: 'assignee',
  Involves: 'involves',
} as const;

export const MaxAgeQualifier = {
  OneMonth: 'one-month',
  ThreeMonths: 'three-months',
  OneYear: 'one-year',
  NoMax: 'no-max',
} as const;

export type QueryQualifier = (typeof QueryQualifier)[keyof typeof QueryQualifier];
export type MaxAgeQualifier = (typeof MaxAgeQualifier)[keyof typeof MaxAgeQualifier];

// Legacy used date-fns subMonths/subYears + format('yyyy-MM-dd').
const isoDay = (d: Date) => d.toISOString().slice(0, 10);
const monthsAgo = (now: Date, n: number) => {
  const d = new Date(now);
  d.setMonth(d.getMonth() - n);
  return isoDay(d);
};

const maxAgeValueMap: Record<MaxAgeQualifier, (now: Date) => string> = {
  [MaxAgeQualifier.OneMonth]: (now) => monthsAgo(now, 1),
  [MaxAgeQualifier.ThreeMonths]: (now) => monthsAgo(now, 3),
  [MaxAgeQualifier.OneYear]: (now) => monthsAgo(now, 12),
  [MaxAgeQualifier.NoMax]: () => '',
};

export const getMaxAgeValue = (qualifier: MaxAgeQualifier, now: Date = new Date()): string => maxAgeValueMap[qualifier](now);

export const RESULT_COUNTS = [3, 6, 9, 12];

export const MAX_AGE_MENU_ITEMS = [
  { label: '1 month', value: MaxAgeQualifier.OneMonth },
  { label: '3 months', value: MaxAgeQualifier.ThreeMonths },
  { label: '1 year', value: MaxAgeQualifier.OneYear },
  { label: 'No maximum', value: MaxAgeQualifier.NoMax },
];

export const issuesBaseQuery = 'is:issue is:open archived:false sort:updated-desc';
export const pullRequestsBaseQuery = 'is:pr is:open archived:false sort:updated-desc';
