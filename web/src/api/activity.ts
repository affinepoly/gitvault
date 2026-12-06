/**
 * Events (the dashboard feed and profile activity). Body shape:
 * `crates/api/gitvault-api-activity/src/response.rs` (`stratocaster_event_hash`).
 * Every timeline is capped at 300 events (`page * per_page > 300` is a 422).
 */
import type { Client } from './client';
import { qs, seg } from './http';

export interface EventActor {
  id: number;
  login: string;
  display_login: string;
  gravatar_id: string;
  url: string;
  avatar_url: string;
}

export interface EventRepo {
  id: number;
  /** `owner/name` */
  name: string;
  url: string;
}

export interface EventOrg {
  id: number;
  login: string;
  gravatar_id: string;
  url: string;
  avatar_url: string;
}

/** Payload fields used by the feed; other keys are kept as unknown. */
export interface EventPayload {
  action?: string;
  ref?: string | null;
  ref_type?: 'branch' | 'tag' | 'repository';
  master_branch?: string;
  description?: string | null;
  size?: number;
  distinct_size?: number;
  head?: string;
  before?: string;
  commits?: { sha: string; message: string; author: { name: string; email: string }; distinct: boolean; url: string }[];
  forkee?: { full_name: string; html_url?: string; description?: string | null };
  issue?: { number: number; title: string; state: string; html_url?: string; pull_request?: unknown; body?: string | null; comments?: number };
  pull_request?: { number: number; title: string; state: string; merged?: boolean; html_url?: string; body?: string | null; additions?: number; deletions?: number; commits?: number };
  comment?: { body: string; html_url?: string };
  release?: { tag_name: string; name: string | null; html_url?: string; body?: string | null; prerelease?: boolean };
  member?: { login: string };
  review?: { state: string; body?: string | null };
  [key: string]: unknown;
}

export type EventType =
  | 'CommitCommentEvent'
  | 'CreateEvent'
  | 'DeleteEvent'
  | 'ForkEvent'
  | 'GollumEvent'
  | 'IssueCommentEvent'
  | 'IssuesEvent'
  | 'MemberEvent'
  | 'PublicEvent'
  | 'PullRequestEvent'
  | 'PullRequestReviewEvent'
  | 'PullRequestReviewCommentEvent'
  | 'PushEvent'
  | 'ReleaseEvent'
  | 'WatchEvent'
  | (string & {});

export interface GitVaultEvent {
  id: string;
  type: EventType;
  actor: EventActor;
  repo: EventRepo | null;
  payload: EventPayload;
  public: boolean;
  created_at: string;
  org?: EventOrg;
}

export interface EventListOptions {
  page?: number;
  per_page?: number;
}

/** The dashboard feed: events received by `login` (private ones for the user themselves). */
export const receivedEvents = (api: Client, login: string, o: EventListOptions = {}): Promise<GitVaultEvent[]> =>
  api.get(`/users/${seg(login)}/received_events${qs({ per_page: 30, ...o })}`);

/** Public events performed by `login` (profile activity). */
export const userPublicEvents = (api: Client, login: string, o: EventListOptions = {}): Promise<GitVaultEvent[]> =>
  api.get(`/users/${seg(login)}/events/public${qs({ per_page: 30, ...o })}`);

export const orgPublicEvents = (api: Client, org: string, o: EventListOptions = {}): Promise<GitVaultEvent[]> =>
  api.get(`/orgs/${seg(org)}/events${qs({ per_page: 30, ...o })}`);
