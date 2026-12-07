/**
 * Issue timeline, after the legacy issue-viewer timeline (TimelinePanel → VirtualIssueTimelinePage →
 * IssueTimelineItem): a Primer `Timeline` whose comments are wrapped with the 40px author avatar
 * (`wrapElement` + `TimelineRowBorder isMajor`) and whose events are `TimelineRow`s. Dividers follow
 * legacy `shouldAddDivider`; consecutive label / assignee changes by one actor are rolled up like the
 * legacy Rolledup*Event components.
 *
 * Data: `GET /repos/{owner}/{repo}/issues/{n}/timeline` (all pages). Pull requests pass `entries`
 * from `buildPullEntries` (reviews and commits merged in) and `pull` for the branch names.
 */
import { imageSrc } from '../../components/safe-url';
import { Timeline } from '@primer/react';

import { buildEntries, shouldAddDivider, type TimelineEntry } from './timeline-entries';

import type { SimpleUser, TimelineItem } from '../../api/issues';
import { ThreadPreview } from '../../legacy/pull-requests/comments/ThreadPreview';
import type { ReviewThread } from '../pulls/review-threads';
import { toStateReasonEnum } from '../../legacy/issue-pr-state/use-issue-pr-state';
import avatarStyles from '../../legacy/commenting/Avatar.module.css';
import { IssueCommentViewer } from '../../legacy/commenting/IssueCommentViewer';
import type { CommentAuthorType } from '../../legacy/commenting/ActivityHeader';
import { GitVaultAvatar } from '../../legacy/gitvault-avatar/GitVaultAvatar';
import {
  AssignedEvent,
  ClosedEvent,
  FallbackEvent,
  LabeledEvent,
  LockedEvent,
  MilestonedEvent,
  RenamedTitleEvent,
  ReopenedEvent,
  UnlockedEvent,
} from '../../legacy/timeline-items/events';
import { CommitsEvent, DraftStateEvent, HeadRefEvent, MergedEvent, ReviewedEvent, ReviewRequestedEvent } from '../../legacy/timeline-items/pull-events';
import type { EventActorFragment } from '../../legacy/timeline-items/row/EventActor';
import { TimelineRowBorder } from '../../legacy/timeline-items/row/TimelineRowBorder';
import { wrapElement } from '../../legacy/timeline-items/utils/LayoutHelpers';
import timelineStyles from '../../legacy/issue-viewer/IssueViewer.module.css';

const FALLBACK_TEXT: Record<string, string> = {
  referenced: 'referenced this issue',
  mentioned: 'mentioned this',
  subscribed: 'subscribed',
  unsubscribed: 'unsubscribed',
  pinned: 'pinned this issue',
  unpinned: 'unpinned this issue',
  transferred: 'transferred this issue',
  comment_deleted: 'deleted a comment',
  merged: 'merged this',
  head_ref_deleted: 'deleted the head branch',
  head_ref_restored: 'restored the head branch',
  head_ref_force_pushed: 'force-pushed the head branch',
  base_ref_changed: 'changed the base branch',
  ready_for_review: 'marked this pull request as ready for review',
  convert_to_draft: 'marked this pull request as draft',
  review_requested: 'requested a review',
  review_request_removed: 'removed a review request',
  review_dismissed: 'dismissed a review',
};

type Props = {
  items: TimelineItem[];
  issueAuthorLogin?: string;
  viewer: SimpleUser | null;
  repository: { isPrivate: boolean; name: string; owner: { login: string } };
  issueUrl: string;
  userHref: (login: string) => string;
  issueHref: (n: number) => string;
  labelHref: (name: string) => string;
  queryHref: (query: string) => string;
  commitHref: (sha: string) => string;
  onReply?: (quoted: string) => void;
  onSaveComment?: (id: number, body: string) => Promise<void>;
  highlightedId?: string;
  /** Pre-built entries (pull requests); defaults to `buildEntries(items)`. */
  entries?: TimelineEntry[];
  pull?: { baseRefName: string; headRefName: string };
  /** Pull requests: the review threads started by a review (legacy ReviewSummaryItem threads). */
  reviewThreads?: (reviewId: number) => ReviewThread[];
  /** Where a thread's "jump to the comment in the diff" link goes. */
  threadHref?: (thread: ReviewThread) => string;
};

export function IssueTimeline(props: Props) {
  const { items, viewer, userHref, issueUrl } = props;
  const entries = props.entries ?? buildEntries(items);
  const actor = (u: SimpleUser | null | undefined): EventActorFragment | null =>
    u ? { login: u.login, avatarUrl: u.avatar_url ?? '', profileResourcePath: userHref(u.login), __typename: u.type } : null;

  if (entries.length === 0) return null;
  return (
    <>
      <h2 className="sr-only">Activity</h2>
      <Timeline id="issue-timeline" data-testid="issue-timeline-container">
        {entries.map((entry, index) => {
          const addDivider = shouldAddDivider(entries, index);
          if (entry.kind === 'comment') {
            const c = entry.item;
            const author = c.user ?? c.actor;
            const login = author?.login ?? 'ghost';
            const avatar = (
              <a
                href={author ? userHref(login) : undefined}
                aria-label={`@${login}'s profile`}
                className={`${author ? avatarStyles.avatarLink : avatarStyles.avatarWithoutLink} ${avatarStyles.avatarOuter}`}
              >
                <GitVaultAvatar
                  alt={login}
                  src={imageSrc(author?.avatar_url)}
                  size={40}
                  className={`${avatarStyles.issueViewerAvatar} ${addDivider ? avatarStyles.avatarWithDivider : avatarStyles.avatarWithoutDivider}`}
                />
              </a>
            );
            const viewerDidAuthor = !!viewer && viewer.login === login;
            const wrapped = (
              <TimelineRowBorder itemKey={entry.key} addDivider={addDivider} isMajor commentParams={{ first: index === 0, last: index === entries.length - 1, viewerDidAuthor }} isHighlighted={props.highlightedId === `issuecomment-${c.id}`}>
                <IssueCommentViewer
                  comment={{
                    id: c.id,
                    body: c.body,
                    url: `${issueUrl}#issuecomment-${c.id}`,
                    createdAt: c.created_at,
                    authorAssociation: String(c.author_association),
                    isHidden: !!c.minimized,
                    minimizedReason: c.minimized?.reason ?? null,
                    repository: props.repository,
                    viewerDidAuthor,
                    viewerCanUpdate: viewerDidAuthor,
                    author: { login, avatarUrl: author?.avatar_url ?? '', profileHref: author ? userHref(login) : undefined, type: author?.type as CommentAuthorType | undefined },
                  }}
                  commentSubjectAuthorLogin={props.issueAuthorLogin}
                  onReply={props.onReply}
                  onSaveBody={viewerDidAuthor && props.onSaveComment ? (b) => props.onSaveComment?.(c.id, b) ?? Promise.resolve() : undefined}
                  issueHref={props.issueHref}
                  userHref={userHref}
                />
              </TimelineRowBorder>
            );
            return wrapElement(wrapped, avatar, entry.key);
          }
          const row = (() => {
            if (entry.kind === 'labels') {
              return <LabeledEvent actor={actor(entry.actor)} createdAt={entry.createdAt} deepLinkUrl={`${issueUrl}#event-${entry.id}`} added={entry.added} removed={entry.removed} labelHref={props.labelHref} />;
            }
            if (entry.kind === 'assignees') {
              return (
                <AssignedEvent
                  actor={actor(entry.actor)}
                  createdAt={entry.createdAt}
                  deepLinkUrl={`${issueUrl}#event-${entry.id}`}
                  added={entry.added.map(actor)}
                  removed={entry.removed.map(actor)}
                />
              );
            }
            if (entry.kind === 'commits') {
              return (
                <CommitsEvent
                  actor={actor(entry.actor)}
                  createdAt={entry.createdAt}
                  deepLinkUrl={props.commitHref(entry.commits[0]?.sha ?? '')}
                  commits={entry.commits.map((c) => ({ sha: c.sha, message: c.commit.message.split('\n')[0] ?? '', url: props.commitHref(c.sha) }))}
                />
              );
            }
            if (entry.kind === 'review') {
              const r = entry.review;
              return <ReviewedEvent actor={actor(r.user)} createdAt={r.submitted_at ?? ''} deepLinkUrl={`${issueUrl}#pullrequestreview-${r.id}`} state={r.state} />;
            }
            const e = entry.item;
            const base = { actor: actor(e.actor), createdAt: e.created_at, deepLinkUrl: `${issueUrl}#event-${e.id}` };
            switch (e.event) {
              case 'closed':
                return (
                  <ClosedEvent
                    {...base}
                    stateReason={toStateReasonEnum(e.state_reason)}
                    stateReasonHref={props.queryHref}
                    commit={e.commit_id ? { abbreviatedOid: e.commit_id.slice(0, 7), url: props.commitHref(e.commit_id) } : undefined}
                  />
                );
              case 'reopened':
                return <ReopenedEvent {...base} />;
              case 'milestoned':
              case 'demilestoned':
                return <MilestonedEvent {...base} title={e.milestone.title ?? ''} removed={e.event === 'demilestoned'} />;
              case 'renamed':
                return <RenamedTitleEvent {...base} previousTitle={e.rename.from ?? ''} currentTitle={e.rename.to ?? ''} />;
              case 'locked':
                return <LockedEvent {...base} lockReason={e.lock_reason} />;
              case 'unlocked':
                return <UnlockedEvent {...base} />;
              case 'merged':
                return (
                  <MergedEvent
                    {...base}
                    baseRefName={props.pull?.baseRefName ?? ''}
                    commit={e.commit_id ? { abbreviatedOid: e.commit_id.slice(0, 7), url: props.commitHref(e.commit_id) } : undefined}
                  />
                );
              case 'head_ref_deleted':
              case 'head_ref_restored':
                return <HeadRefEvent {...base} restored={e.event === 'head_ref_restored'} headRefName={props.pull?.headRefName ?? ''} />;
              case 'review_requested':
              case 'review_request_removed':
                return <ReviewRequestedEvent {...base} removed={e.event === 'review_request_removed'} reviewer={actor(e.requested_reviewer)} />;
              case 'ready_for_review':
              case 'convert_to_draft':
                return <DraftStateEvent {...base} draft={e.event === 'convert_to_draft'} />;
              default:
                return <FallbackEvent {...base} text={FALLBACK_TEXT[e.event] ?? e.event.replace(/_/g, ' ')} />;
            }
          })();
          const reviewBody =
            entry.kind === 'review' && entry.review.body.trim() ? (
              <div className="mb-3 border rounded-2 overflow-hidden" style={{ marginLeft: 'var(--base-size-40, 40px)' }}>
                <IssueCommentViewer
                  comment={{
                    id: entry.review.id,
                    body: entry.review.body,
                    url: `${issueUrl}#pullrequestreview-${entry.review.id}`,
                    createdAt: entry.review.submitted_at ?? '',
                    authorAssociation: String(entry.review.author_association),
                    isHidden: false,
                    minimizedReason: null,
                    repository: props.repository,
                    viewerDidAuthor: !!viewer && viewer.login === entry.review.user?.login,
                    viewerCanUpdate: false,
                    author: {
                      login: entry.review.user?.login ?? 'ghost',
                      avatarUrl: entry.review.user?.avatar_url ?? '',
                      profileHref: entry.review.user ? userHref(entry.review.user.login) : undefined,
                    },
                  }}
                  commentSubjectAuthorLogin={props.issueAuthorLogin}
                  onReply={props.onReply}
                  issueHref={props.issueHref}
                  userHref={userHref}
                />
              </div>
            ) : null;
          const threads = entry.kind === 'review' ? (props.reviewThreads?.(entry.review.id) ?? []) : [];
          const reviewThreads = threads.length ? (
            <div className="d-flex flex-column gap-3 mb-3" style={{ marginLeft: 'var(--base-size-40, 40px)' }}>
              {threads.map((t) => (
                <ThreadPreview key={t.id} thread={t} href={props.threadHref?.(t) ?? `#r${t.id}`} />
              ))}
            </div>
          ) : null;
          return wrapElement(
            <TimelineRowBorder itemKey={entry.key} addDivider={addDivider} isMajor={false}>
              {row}
              {reviewBody}
              {reviewThreads}
            </TimelineRowBorder>,
            undefined,
            entry.key,
          );
        })}
      </Timeline>
      <div className={timelineStyles.commentsContainer} />
    </>
  );
}
