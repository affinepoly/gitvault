/**
 * Legacy sources: packages/repos-pulse/components/{PullRequestSection,IssueSection,
 * UnresolvedConversations,Releases}.tsx with their CSS modules (copied unchanged) and
 * ConversationList.module.css. Changed: the four sections share a file; `Link--primary` is
 * styles/legacy.module.css; the never-rendered "[Example …]" fallbacks and `hpcAttrs` are dropped.
 */
import { CommentDiscussionIcon, GitMergeIcon, GitPullRequestIcon, IssueClosedIcon, IssueOpenedIcon, TagIcon, type Icon } from '@primer/octicons-react';
import { Link } from '@primer/react';
import { RelativeTime } from '../../../components/RelativeTime';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import type { InfographicDataPoint } from '../../../api/insights';
import legacy from '../../../styles/legacy.module.css';
import { createRelativeTimeProps, pluralize } from '../helpers/infographic-helpers';
import conversationStyles from './ConversationList.module.css';
import issueStyles from './IssueSection.module.css';
import prStyles from './PullRequestSection.module.css';
import releaseStyles from './Releases.module.css';
import convoStyles from './UnresolvedConversations.module.css';

function Heading({ id, children }: { id: string; children: ReactNode }) {
  return (
    <div>
      <h3 className={conversationStyles.conversationListHeading} id={id}>
        <span className={conversationStyles.inner}>{children}</span>
      </h3>
    </div>
  );
}

function Row({ icon: IconC, iconClass, item, title, meta }: { icon: Icon; iconClass: string; item: InfographicDataPoint; title: ReactNode; meta: ReactNode }) {
  return (
    <li className="clearfix">
      <IconC className={`${iconClass} float-left mt-1`} />
      <div className="overflow-hidden pl-2">
        <Link href={item.path} className={clsx('h4 mb-1 markdown-title', legacy.linkPrimary)}>
          {title}
        </Link>
        <p className="color-fg-muted text-small">{meta}</p>
      </div>
    </li>
  );
}

export function PullRequestSection({ type, peopleCount = 0, pullRequests = [] }: { type: 'merged' | 'opened'; peopleCount?: number; pullRequests?: InfographicDataPoint[] }) {
  if (!pullRequests.length) return null;
  const count = pullRequests.length;
  const IconC = type === 'merged' ? GitMergeIcon : GitPullRequestIcon;
  const iconClass = type === 'merged' ? 'color-fg-done' : 'color-fg-success';
  const title = type === 'merged' ? `${pluralize(count, 'pull request')} merged` : `${pluralize(count, 'pull request')} opened`;
  return (
    <section className={prStyles.section}>
      <Heading id={type === 'merged' ? 'merged-pull-requests' : 'opened-pull-requests'}>
        <IconC className={iconClass} /> <strong className="color-fg-default">{count}</strong> {title} by <strong className="color-fg-default">{peopleCount}</strong> {pluralize(peopleCount, 'person', 'people')}
      </Heading>
      <ul className="list-style-none my-4">
        {pullRequests.map((pr) => (
          <Row
            key={pr.number}
            icon={IconC}
            iconClass={iconClass}
            item={pr}
            title={pr.title}
            meta={
              <>
                <span>#{pr.number}</span> {type} <RelativeTime {...createRelativeTimeProps(pr.mergedAt ?? pr.createdAt)} />
              </>
            }
          />
        ))}
      </ul>
    </section>
  );
}

export function IssueSection({ type, peopleCount = 0, issues = [] }: { type: 'opened' | 'closed'; peopleCount?: number; issues?: InfographicDataPoint[] }) {
  if (!issues.length) return null;
  const count = issues.length;
  const IconC = type === 'opened' ? IssueOpenedIcon : IssueClosedIcon;
  const iconClass = type === 'opened' ? 'color-fg-success' : 'color-fg-done';
  const title = type === 'opened' ? `${pluralize(count, 'issue')} opened` : `${pluralize(count, 'issue')} closed`;
  return (
    <section className={issueStyles.section}>
      <Heading id={type === 'opened' ? 'opened-issues' : 'closed-issues'}>
        <IconC className={iconClass} /> <strong className="color-fg-default">{count}</strong> {title} by <strong className="color-fg-default">{peopleCount}</strong> {pluralize(peopleCount, 'person', 'people')}
      </Heading>
      <ul className="list-style-none my-4">
        {issues.map((issue) => (
          <Row
            key={issue.number}
            icon={IconC}
            iconClass={iconClass}
            item={issue}
            title={issue.title}
            meta={
              <>
                <span>#{issue.number}</span> {type} <RelativeTime {...createRelativeTimeProps(issue.closedAt ?? issue.createdAt)} />
              </>
            }
          />
        ))}
      </ul>
    </section>
  );
}

export function UnresolvedConversations({ conversations = [] }: { conversations?: InfographicDataPoint[] }) {
  if (!conversations.length) return null;
  const count = conversations.length;
  return (
    <section className={convoStyles.section}>
      <Heading id="unresolved-conversations">
        <CommentDiscussionIcon className="color-fg-muted" /> <strong className="color-fg-default">{count}</strong> {pluralize(count, 'Unresolved conversation', 'Unresolved conversations')}
      </Heading>
      <p className={convoStyles.description}>
        Sometimes conversations happen on old items that aren&apos;t yet closed. Here is a list of all the Issues and Pull Requests with unresolved conversations.
      </p>
      <ul className="list-style-none my-4">
        {conversations.map((c) => (
          <Row
            key={c.number}
            icon={CommentDiscussionIcon}
            iconClass={convoStyles.icon ?? ''}
            item={c}
            title={c.title}
            meta={
              <>
                <span>#{c.number}</span> commented on <RelativeTime {...createRelativeTimeProps(c.createdAt)} prefix="" /> • {c.commentsCount} {pluralize(c.commentsCount ?? 0, 'new comment', 'new comments')}
              </>
            }
          />
        ))}
      </ul>
    </section>
  );
}

export function Releases({ peopleCount = 0, releases = [] }: { peopleCount?: number; releases?: InfographicDataPoint[] }) {
  if (!releases.length) return null;
  const count = releases.length;
  return (
    <section className={releaseStyles.section}>
      <Heading id="releases">
        <TagIcon /> <strong className="color-fg-default">{count}</strong> {pluralize(count, 'release', 'releases')} published by <strong className="color-fg-default">{peopleCount}</strong> {pluralize(peopleCount, 'person', 'people')}
      </Heading>
      <ul className="list-style-none my-4">
        {releases.map((r) => (
          <Row key={r.number} icon={TagIcon} iconClass="" item={r} title={r.title} meta={<RelativeTime {...createRelativeTimeProps(r.createdAt)} />} />
        ))}
      </ul>
    </section>
  );
}
