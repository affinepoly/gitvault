/**
 * Activity feed (received events). Legacy renders the dashboard feed on the
 * server (`dashboard/feed` partials; no React source in the dump), so this is
 * our own code reproducing that markup with Primer CSS classes: actor avatar,
 * one-line summary with relative time, and a card for the subject (repository,
 * commits, issue, pull request, release, comment).
 */
import { arr } from '../../api/shape';
import {
  CommentIcon,
  GitBranchIcon,
  GitCommitIcon,
  GitPullRequestIcon,
  IssueClosedIcon,
  IssueOpenedIcon,
  RepoForkedIcon,
  RepoIcon,
  StarFillIcon,
  TagIcon,
} from '@primer/octicons-react';
import { Label } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Blankslate } from '@primer/react/experimental';
import type { ReactNode } from 'react';

import type { EventPayload, GitVaultEvent } from '../../api/activity';
import { GitVaultAvatar } from '../../legacy/shims/avatar';
import { commitPath, issuePath, pullRequestPath, releasePath, repositoryPath, treePath, userPath } from '../../legacy/shims/paths';
import styles from './Feed.module.css';

const split = (full: string) => {
  const [owner = '', repo = ''] = full.split('/');
  return { owner, repo };
};

function RepoLink({ full }: { full: string }) {
  return (
    <a className={styles.link} href={repositoryPath(split(full))}>
      {full}
    </a>
  );
}

function UserLink({ login }: { login: string }) {
  return (
    <a className={styles.link} href={userPath({ login })}>
      {login}
    </a>
  );
}

const firstLine = (s: string) => s.split('\n')[0] ?? '';
const branchOf = (ref: string | null | undefined) => (ref ?? '').replace(/^refs\/(heads|tags)\//, '');

/** One-line summary after the actor, legacy wording. */
function summary(e: GitVaultEvent): ReactNode {
  const repo = e.repo?.name ?? '';
  const p: EventPayload = e.payload;
  switch (e.type) {
    case 'WatchEvent':
      return <>starred <RepoLink full={repo} /></>;
    case 'ForkEvent':
      return <>forked <RepoLink full={p.forkee?.full_name ?? ''} /> from <RepoLink full={repo} /></>;
    case 'CreateEvent':
      if (p.ref_type === 'repository') return <>created a repository <RepoLink full={repo} /></>;
      return <>created a {p.ref_type} <a className={styles.link} href={treePath({ ...split(repo), ref: p.ref ?? '' })}>{p.ref}</a> in <RepoLink full={repo} /></>;
    case 'DeleteEvent':
      return <>deleted {p.ref_type} <span className="text-bold">{p.ref}</span> in <RepoLink full={repo} /></>;
    case 'PushEvent':
      return <>pushed to <a className={styles.link} href={treePath({ ...split(repo), ref: branchOf(p.ref) })}>{branchOf(p.ref)}</a> in <RepoLink full={repo} /></>;
    case 'PullRequestEvent':
      return <>{p.action === 'closed' && p.pull_request?.merged ? 'merged' : p.action} a pull request in <RepoLink full={repo} /></>;
    case 'PullRequestReviewEvent':
      return <>reviewed a pull request in <RepoLink full={repo} /></>;
    case 'IssuesEvent':
      return <>{p.action} an issue in <RepoLink full={repo} /></>;
    case 'IssueCommentEvent':
      return <>commented on {p.issue?.pull_request ? 'pull request' : 'issue'} <a className={styles.link} href={issuePath({ ...split(repo), number: p.issue?.number ?? 0 })}>#{p.issue?.number}</a> in <RepoLink full={repo} /></>;
    case 'ReleaseEvent':
      return <>released <a className={styles.link} href={releasePath({ ...split(repo), tag: p.release?.tag_name ?? '' })}>{p.release?.name || p.release?.tag_name}</a> of <RepoLink full={repo} /></>;
    case 'PublicEvent':
      return <>made <RepoLink full={repo} /> public</>;
    case 'MemberEvent':
      return <>{p.action} <UserLink login={p.member?.login ?? ''} /> to <RepoLink full={repo} /></>;
    default:
      return <>{e.type.replace(/Event$/, '').replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase()} in <RepoLink full={repo} /></>;
  }
}

function Card({ children }: { children: ReactNode }) {
  return <div className={`p-3 mt-2 ${styles.card}`}>{children}</div>;
}

function body(e: GitVaultEvent): ReactNode {
  const repo = e.repo?.name ?? '';
  const loc = split(repo);
  const p = e.payload;
  switch (e.type) {
    case 'WatchEvent':
    case 'PublicEvent':
    case 'MemberEvent':
      return (
        <Card>
          <div className="d-flex flex-items-center">
            <RepoIcon className="color-fg-muted mr-2" />
            <RepoLink full={repo} />
          </div>
        </Card>
      );
    case 'ForkEvent':
      return (
        <Card>
          <div className="d-flex flex-items-center">
            <RepoForkedIcon className="color-fg-muted mr-2" />
            <RepoLink full={p.forkee?.full_name ?? ''} />
          </div>
          {p.forkee?.description ? <p className="color-fg-muted f6 mt-1 mb-0">{p.forkee.description}</p> : null}
        </Card>
      );
    case 'CreateEvent':
      return p.description ? (
        <Card>
          <div className="d-flex flex-items-center">
            {p.ref_type === 'tag' ? <TagIcon className="color-fg-muted mr-2" /> : <GitBranchIcon className="color-fg-muted mr-2" />}
            <RepoLink full={repo} />
          </div>
          <p className="color-fg-muted f6 mt-1 mb-0">{p.description}</p>
        </Card>
      ) : null;
    case 'PushEvent': {
      const commits = p.commits ?? [];
      const shown = commits.slice(0, 2);
      const more = (p.size ?? commits.length) - shown.length;
      return (
        <Card>
          <div className="f6 color-fg-muted mb-2">
            {p.size ?? commits.length} {(p.size ?? commits.length) === 1 ? 'commit' : 'commits'} to <span className="text-bold">{branchOf(p.ref)}</span>
          </div>
          <ul className="list-style-none">
            {shown.map((c) => (
              <li key={c.sha} className="d-flex flex-items-baseline mt-1">
                <GitCommitIcon className="color-fg-muted mr-2 flex-shrink-0" />
                <a className="text-mono f6 mr-2" href={commitPath({ ...loc, sha: c.sha })}>{c.sha.slice(0, 7)}</a>
                <span className={`f6 ${styles.truncate}`}>{firstLine(c.message)}</span>
              </li>
            ))}
          </ul>
          {more > 0 ? <div className="f6 mt-2"><a className={styles.mutedLink} href={`${repositoryPath(loc)}/compare/${p.before?.slice(0, 10) ?? ''}...${p.head?.slice(0, 10) ?? ''}`}>{more} more {more === 1 ? 'commit' : 'commits'} »</a></div> : null}
        </Card>
      );
    }
    case 'PullRequestEvent':
    case 'PullRequestReviewEvent': {
      const pr = p.pull_request;
      if (!pr) return null;
      return (
        <Card>
          <div className="d-flex flex-items-start">
            <GitPullRequestIcon className={`${pr.state === 'open' ? 'color-fg-open' : pr.merged ? 'color-fg-done' : 'color-fg-closed'} mr-2 mt-1 flex-shrink-0`} />
            <div className="min-width-0">
              <a className={`${styles.link} f5`} href={pullRequestPath({ ...loc, number: pr.number })}>{pr.title}</a>
              <span className="color-fg-muted ml-1">#{pr.number}</span>
              {pr.body ? <p className={`color-fg-muted f6 mt-1 mb-0 ${styles.excerpt}`}>{pr.body}</p> : null}
              {pr.commits !== undefined ? (
                <div className="f6 color-fg-muted mt-2">
                  {pr.commits} {pr.commits === 1 ? 'commit' : 'commits'} · <span className="color-fg-success">+{pr.additions}</span> <span className="color-fg-danger">−{pr.deletions}</span>
                </div>
              ) : null}
            </div>
          </div>
        </Card>
      );
    }
    case 'IssuesEvent': {
      const issue = p.issue;
      if (!issue) return null;
      const Icon = issue.state === 'open' ? IssueOpenedIcon : IssueClosedIcon;
      return (
        <Card>
          <div className="d-flex flex-items-start">
            <Icon className={`${issue.state === 'open' ? 'color-fg-open' : 'color-fg-done'} mr-2 mt-1 flex-shrink-0`} />
            <div className="min-width-0">
              <a className={`${styles.link} f5`} href={issuePath({ ...loc, number: issue.number })}>{issue.title}</a>
              <span className="color-fg-muted ml-1">#{issue.number}</span>
              {issue.body ? <p className={`color-fg-muted f6 mt-1 mb-0 ${styles.excerpt}`}>{issue.body}</p> : null}
              {issue.comments ? (
                <div className="f6 color-fg-muted mt-2">
                  <CommentIcon size={12} /> {issue.comments}
                </div>
              ) : null}
            </div>
          </div>
        </Card>
      );
    }
    case 'IssueCommentEvent':
      return (
        <Card>
          <a className={styles.link} href={issuePath({ ...loc, number: p.issue?.number ?? 0 })}>{p.issue?.title}</a>
          {p.comment?.body ? <p className={`color-fg-muted f6 mt-1 mb-0 ${styles.excerpt}`}>{p.comment.body}</p> : null}
        </Card>
      );
    case 'ReleaseEvent':
      return (
        <Card>
          <div className="d-flex flex-items-center">
            <TagIcon className="color-fg-muted mr-2" />
            <a className={styles.link} href={releasePath({ ...loc, tag: p.release?.tag_name ?? '' })}>{p.release?.name || p.release?.tag_name}</a>
            {p.release?.prerelease ? <Label variant="attention" className="ml-2">Pre-release</Label> : null}
          </div>
          {p.release?.body ? <p className={`color-fg-muted f6 mt-1 mb-0 ${styles.excerpt}`}>{p.release.body}</p> : null}
        </Card>
      );
    default:
      return null;
  }
}

export function FeedItem({ event: e }: { event: GitVaultEvent }) {
  return (
    <article className={`d-flex flex-items-start py-3 ${styles.item}`} aria-label={`${e.actor.display_login} ${e.type}`}>
      <a className="mr-3 flex-shrink-0" href={userPath({ login: e.actor.login })} aria-label={e.actor.display_login}>
        <GitVaultAvatar src={e.actor.avatar_url} size={32} alt="" />
      </a>
      <div className="d-flex flex-column width-full min-width-0">
        <div className="d-flex flex-items-baseline flex-justify-between">
          <div className="color-fg-muted">
            {e.type === 'WatchEvent' ? <StarFillIcon className="color-fg-attention mr-1" size={14} /> : null}
            <UserLink login={e.actor.display_login} /> {summary(e)}{' '}
            <span className="f6 no-wrap">
              · <RelativeTime datetime={e.created_at} />
            </span>
          </div>
        </div>
        {body(e)}
      </div>
    </article>
  );
}

export function Feed({ events: raw }: { events: GitVaultEvent[] }) {
  // Events without an actor or repository (malformed responses) are left out.
  const events = arr(raw).filter((e) => typeof e?.actor?.login === 'string' && typeof e.repo?.name === 'string');
  if (events.length === 0) {
    return (
      <Blankslate>
        <Blankslate.Heading>No activity yet</Blankslate.Heading>
        <Blankslate.Description>Follow people and star repositories to see their activity here.</Blankslate.Description>
      </Blankslate>
    );
  }
  return (
    <div className={styles.feed}>
      {events.map((e) => (
        <FeedItem key={e.id} event={e} />
      ))}
    </div>
  );
}
