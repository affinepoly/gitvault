/*
 * Ported from the legacy frontend: packages/code-view-shared/components/LatestCommit.tsx.
 * Kept: structure (attribution, truncated message, details toggle, SHA · relative time, History
 * button with the commit count), Primer components and class names. Changed: data from
 * `GET /commits?sha=&path=&per_page=1` (count from the Link header) instead of the Rails payload;
 * checks badge and hovercards dropped. The CSS module rules were stripped from the dump and are
 * re-written (LatestCommit.module.css).
 */
import { validCommits } from '../api/shape';
import { AlertFillIcon, EllipsisIcon, HistoryIcon } from '@primer/octicons-react';
import { IconButton, LinkButton, Link as PrimerLink, Tooltip } from '@primer/react';
import { RelativeTime } from '../components/RelativeTime';
import { SkeletonText } from '@primer/react/experimental';
import { clsx } from 'clsx';
import { useState } from 'react';
import { Link } from 'react-router-dom';

import type { Commit } from '../api';
import { useApi } from '../app/ApiContext';
import { commitPath, commitsPath, type RepoLoc } from '../app/paths';
import { useAsync } from '../components/common';
import { UserAvatar } from '../shell/UserAvatar';
import styles from './LatestCommit.module.css';
import legacy from '../styles/legacy.module.css';

export function useLatestCommit(loc: RepoLoc, refName: string, path: string) {
  const { api } = useApi();
  return useAsync(() => api.commits(loc, { sha: refName, path: path || undefined, perPage: 1 }), [api, loc, refName, path]);
}

/** Bordered single-line variant used above a tree or file (legacy LatestCommitSingleLine). */
export function LatestCommitSingleLine({ loc, refName, path }: { loc: RepoLoc; refName: string; path: string }) {
  return (
    <div className={clsx(styles.SingleLine, 'd-flex flex-column border rounded-2 mb-3 pl-1')}>
      <LatestCommitContent loc={loc} refName={refName} path={path} />
    </div>
  );
}

export function LatestCommitContent({ loc, refName, path }: { loc: RepoLoc; refName: string; path: string }) {
  const state = useLatestCommit(loc, refName, path);
  const [detailsOpen, setDetailsOpen] = useState(false);
  const commit = state.status === 'ok' ? (validCommits(state.data.commits)[0] ?? null) : null;
  const count = state.status === 'ok' ? state.data.total : null;
  const [, ...bodyLines] = commit ? commit.commit.message.split('\n') : [];
  const body = bodyLines.join('\n').trim();

  return (
    <>
      <div className={styles.Box}>
        <h2 className="sr-only">Latest commit</h2>
        {state.status === 'error' ? (
          <span className="fgColor-attention" data-testid="latest-commit-error-message">
            <AlertFillIcon />
            &nbsp;Cannot retrieve latest commit at this time.
          </span>
        ) : state.status === 'loading' ? (
          <SkeletonText size="bodySmall" maxWidth={120} />
        ) : commit ? (
          <CommitSummary loc={loc} commit={commit} hasBody={!!body} detailsOpen={detailsOpen} setDetailsOpen={setDetailsOpen} />
        ) : (
          <span className="fgColor-muted">No commits yet</span>
        )}
        <div className="d-flex flex-shrink-0 gap-2">
          {commit ? (
            <div data-testid="latest-commit-details" className="d-none d-sm-flex flex-items-center">
              <span className="d-flex flex-nowrap fgColor-muted f6">
                <PrimerLink as={Link} to={commitPath(loc, commit.sha)} className={legacy.linkSecondary} aria-label={`Commit ${commit.sha.slice(0, 7)}`}>
                  {commit.sha.slice(0, 7)}
                </PrimerLink>
                &nbsp;·&nbsp;
                <RelativeTime datetime={commit.commit.committer.date} tense="past" />
              </span>
            </div>
          ) : null}
          <div className="d-flex gap-2">
            <h2 className="sr-only">History</h2>
            <LinkButton
              as={Link}
              to={commitsPath(loc, refName, path)}
              className={clsx(styles.linkButton, 'd-none d-lg-flex flex-items-center fgColor-default')}
              variant="invisible"
              size="small"
              leadingVisual={HistoryIcon}
            >
              <span className="fgColor-default">{commitCountLabel(count)}</span>
            </LinkButton>
            <div className="d-flex d-lg-none">
              <Tooltip text={commitCountLabel(count)}>
                <LinkButton as={Link} to={commitsPath(loc, refName, path)} variant="invisible" size="small" leadingVisual={HistoryIcon} aria-label="View commit history for this file." />
              </Tooltip>
            </div>
          </div>
        </div>
      </div>
      {detailsOpen && commit && body ? (
        <div className="d-flex">
          <div className="bgColor-muted border-top rounded-bottom-2 px-3 py-2 flex-1">
            <pre className={clsx(styles.Body, 'fgColor-muted')}>{body}</pre>
          </div>
        </div>
      ) : null}
    </>
  );
}

function CommitSummary({ loc, commit, hasBody, detailsOpen, setDetailsOpen }: { loc: RepoLoc; commit: Commit; hasBody: boolean; detailsOpen: boolean; setDetailsOpen: (o: boolean) => void }) {
  const message = commit.commit.message.split('\n')[0] ?? '';
  const login = commit.author?.login;
  return (
    <div data-testid="latest-commit" className={styles.Box_1}>
      <div className={styles.Author}>
        <UserAvatar login={login ?? commit.commit.author.name} src={commit.author?.avatar_url} size={20} />
        <span className={styles.AuthorName} title={commit.commit.author.email}>
          {login ?? commit.commit.author.name}
        </span>
      </div>
      <div className={clsx('d-none d-sm-flex', styles.Box_2)}>
        <div className={clsx(legacy.truncate, 'flex-items-center f5')}>
          <PrimerLink as={Link} to={commitPath(loc, commit.sha)} className={clsx(legacy.truncateText, legacy.linkSecondary)} title={message} data-testid="latest-commit-html">
            {message}
          </PrimerLink>
        </div>
        {hasBody ? (
          <IconButton
            aria-label="Open commit details"
            icon={EllipsisIcon}
            onClick={() => setDetailsOpen(!detailsOpen)}
            variant="invisible"
            aria-pressed={detailsOpen}
            aria-expanded={detailsOpen}
            size="small"
            className={styles.IconButton}
          />
        ) : null}
      </div>
      <span className="d-flex d-sm-none fgColor-muted f6">
        <RelativeTime datetime={commit.commit.committer.date} tense="past" />
      </span>
    </div>
  );
}

function commitCountLabel(count: number | null) {
  if (count == null) return 'History';
  return count === 1 ? '1 Commit' : `${count.toLocaleString()} Commits`;
}
