/**
 * Notifications inbox and subscriptions. Shapes:
 * `crates/api/gitvault-api-notify/src/handlers.rs` (thread, thread subscription,
 * repository subscription bodies).
 */
import type { Client } from './client';
import { qs, send, seg } from './http';
import type { Repository } from './users';

export type NotificationReason =
  | 'approval_requested'
  | 'assign'
  | 'author'
  | 'ci_activity'
  | 'comment'
  | 'invitation'
  | 'manual'
  | 'member_feature_requested'
  | 'mention'
  | 'review_requested'
  | 'security_alert'
  | 'security_advisory_credit'
  | 'state_change'
  | 'subscribed'
  | 'team_mention'
  | (string & {});

export type SubjectType = 'Issue' | 'PullRequest' | 'Commit' | 'Release' | 'Discussion' | 'CheckSuite' | 'RepositoryVulnerabilityAlert' | (string & {});

export interface Thread {
  id: string;
  repository: Repository;
  subject: { title: string; url: string | null; latest_comment_url: string | null; type: SubjectType };
  reason: NotificationReason;
  unread: boolean;
  updated_at: string;
  last_read_at: string | null;
  url: string;
  subscription_url: string;
}

export interface ThreadSubscription {
  subscribed: boolean;
  ignored: boolean;
  reason: string | null;
  created_at: string | null;
  url: string;
  thread_url: string;
}

export interface RepoSubscription {
  subscribed: boolean;
  ignored: boolean;
  reason: string | null;
  created_at: string | null;
  url: string;
  repository_url: string;
}

export interface NotificationListOptions {
  all?: boolean;
  participating?: boolean;
  since?: string;
  before?: string;
  page?: number;
  per_page?: number;
}

export const notifications = (api: Client, o: NotificationListOptions = {}): Promise<Thread[]> =>
  api.get(`/notifications${qs({ per_page: 50, ...o })}`);

export const thread = (api: Client, id: string): Promise<Thread> => api.get(`/notifications/threads/${seg(id)}`);

/** Mark one thread as read (`PATCH`, 205). */
export const markThreadRead = (api: Client, id: string): Promise<void> => send(api, 'PATCH', `/notifications/threads/${seg(id)}`);

/** Mark one thread as done (`DELETE`, 204): it leaves the inbox. */
export const markThreadDone = (api: Client, id: string): Promise<void> => send(api, 'DELETE', `/notifications/threads/${seg(id)}`);

/** Mark everything (up to `last_read_at`) as read (`PUT`, 202 or 205). */
export const markAllRead = (api: Client, lastReadAt?: string): Promise<unknown> =>
  send(api, 'PUT', '/notifications', lastReadAt ? { last_read_at: lastReadAt, read: true } : { read: true });

export const markRepoRead = (api: Client, owner: string, repo: string, lastReadAt?: string): Promise<unknown> =>
  send(api, 'PUT', `/repos/${seg(owner)}/${seg(repo)}/notifications`, lastReadAt ? { last_read_at: lastReadAt } : {});

export const threadSubscription = (api: Client, id: string): Promise<ThreadSubscription> =>
  api.get(`/notifications/threads/${seg(id)}/subscription`);
export const setThreadSubscription = (api: Client, id: string, ignored: boolean): Promise<ThreadSubscription> =>
  send(api, 'PUT', `/notifications/threads/${seg(id)}/subscription`, { ignored });
export const deleteThreadSubscription = (api: Client, id: string): Promise<void> =>
  send(api, 'DELETE', `/notifications/threads/${seg(id)}/subscription`);

export const repoSubscription = (api: Client, owner: string, repo: string): Promise<RepoSubscription> =>
  api.get(`/repos/${seg(owner)}/${seg(repo)}/subscription`);
/** Watch (`subscribed: true`) or ignore (`ignored: true`) a repository. */
export const setRepoSubscription = (api: Client, owner: string, repo: string, s: { subscribed: boolean; ignored: boolean }): Promise<RepoSubscription> =>
  send(api, 'PUT', `/repos/${seg(owner)}/${seg(repo)}/subscription`, s);
/** Back to "participating and @mentions" (no subscription). */
export const deleteRepoSubscription = (api: Client, owner: string, repo: string): Promise<void> =>
  send(api, 'DELETE', `/repos/${seg(owner)}/${seg(repo)}/subscription`);
