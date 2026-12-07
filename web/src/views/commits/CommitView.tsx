/*
 * Commit page (`/{owner}/{repo}/commit/{sha}`), after the legacy packages/commits routes/Commit.tsx
 * and components/Commit/header/CommitHeader.tsx (+ CommitHeader.module.css, copied to
 * src/legacy/commits): PageHeader "Commit {short sha}" with Browse files, the attribution line
 * (avatar, author, "committed", relative time), the message panel (subject and body in mono),
 * the parents / sha line with copy, the "N files changed" bar with the legacy DiffStats, then the changed
 * files (diff file tree and unified diffs, shared with the compare page).
 * Changes: data from `GET /repos/{o}/{r}/commits/{sha}`; the message is shown as text (legacy
 * rendered server HTML); branch / tag containment, comments, split view and the deferred
 * check status are dropped (no REST data).
 */
import { FileCodeIcon } from '@primer/octicons-react';
import { Button, IconButton, Link as PrimerLink, PageHeader, Tooltip } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { clsx } from 'clsx';
import { useEffect } from 'react';
import { Link, useParams } from 'react-router-dom';

import type { Commit } from '../../api';
import { useApi } from '../../app/ApiContext';
import { commitPath, ownerPath, treePath, type RepoLoc } from '../../app/paths';
import { Async, useAsync } from '../../components/common';
import styles from '../../legacy/commits/CommitHeader.module.css';
import { CopyToClipboardIconButton } from '../../legacy/diff-file-header/CopyToClipboardIconButton';
import { DiffStats } from '../../legacy/diffs/DiffStats';
import { useCurrentRepo } from '../../repos/RepoContext';
import { UserAvatar } from '../../shell/UserAvatar';
import { ChangedFiles } from '../CompareView';
import { splitMessage } from './commit-helpers';

export function CommitView() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const sha = useParams().sha ?? '';
  const state = useAsync(() => api.commit(loc, sha), [api, loc, sha]);
  useEffect(() => {
    if (state.status === 'ok') document.title = `${splitMessage(state.data.commit.message).subject} · ${loc.owner}/${loc.repo}@${state.data.sha.slice(0, 7)}`;
  }, [state, loc]);
  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <Async state={state} label="Loading commit…">
        {(c) => (
          <>
            <CommitHeader loc={loc} commit={c} />
            <div className="mt-3">
              <ChangedFiles files={c.files ?? []} />
            </div>
          </>
        )}
      </Async>
    </div>
  );
}

function CommitHeader({ loc, commit }: { loc: RepoLoc; commit: Commit }) {
  const short = commit.sha.slice(0, 7);
  const { subject, body } = splitMessage(commit.commit.message);
  const login = commit.author?.login;
  const files = commit.files ?? [];
  const stats = commit.stats ?? { additions: files.reduce((n, f) => n + f.additions, 0), deletions: files.reduce((n, f) => n + f.deletions, 0), total: 0 };
  return (
    <PageHeader>
      <PageHeader.TitleArea variant="large" className={styles.PageHeader_TitleArea}>
        <PageHeader.Title as="h1" className={clsx('f2', styles.PageHeader_Title)}>
          Commit <span className="text-mono bgColor-muted rounded p-1">{short}</span>
        </PageHeader.Title>
      </PageHeader.TitleArea>
      <PageHeader.Actions className={styles['commit-header-actions']}>
        <div className="d-flex gap-2 flex-items-center flex-md-justify-end">
          <Tooltip text="Browse the repository at this point in the history" type="description" direction="sw">
            <Button as={Link} to={treePath(loc, commit.sha)} leadingVisual={FileCodeIcon} className={clsx('d-none d-md-flex', styles.browseFilesTooltip, styles.browseFilesButton)}>
              Browse files
            </Button>
          </Tooltip>
          <IconButton as={Link} to={treePath(loc, commit.sha)} icon={FileCodeIcon} aria-label="Browse files" className="d-flex d-md-none" />
        </div>
      </PageHeader.Actions>
      <PageHeader.Description>
        <div className="d-flex flex-column gap-2 width-full">
          <div className="d-flex flex-items-center flex-wrap color-fg-muted" style={{ gap: 'var(--base-size-4)' }}>
            <UserAvatar login={login ?? commit.commit.author.name} src={commit.author?.avatar_url} size={20} />
            {login ? (
              <PrimerLink as={Link} to={ownerPath(login)} className="text-bold" style={{ color: 'var(--fgColor-default)' }}>
                {login}
              </PrimerLink>
            ) : (
              <span className="text-bold color-fg-default" title={commit.commit.author.email}>
                {commit.commit.author.name}
              </span>
            )}
            <span>committed</span>
            <RelativeTime datetime={commit.commit.committer.date} tense="past" />
          </div>
          <div className="color-bg-default position-relative border rounded-2 color-border-default mt-2 d-flex flex-column pt-0">
            <div className={styles.commitMessageContainer}>
              <span className="ws-pre-wrap f5 wb-break-word text-mono">{subject}</span>
              {body ? <span className="ws-pre-wrap f6 wb-break-word text-mono mt-2 d-block">{body}</span> : null}
            </div>
            <div className={styles.commitBranchContainer} data-files-changed-active="true">
              <div className="d-flex flex-row flex-items-center" />
              <pre className="color-fg-muted d-flex flex-items-center">
                {`${commit.parents.length} parent${commit.parents.length === 1 ? '' : 's'} `}
                {commit.parents.map((p, i) => (
                  <span key={p.sha}>
                    {i !== 0 ? ' + ' : ''}
                    <PrimerLink as={Link} to={commitPath(loc, p.sha)} className="color-fg-default" inline>
                      {p.sha.slice(0, 7)}
                    </PrimerLink>
                  </span>
                ))}
                {' commit '}
                <span className="fgColor-default">{short}</span>
                <CopyToClipboardIconButton textToCopy={commit.sha} ariaLabel={`Copy full SHA for ${short}`} size="small" tooltipProps={{ direction: 'sw' }} />
              </pre>
            </div>
            <div className={styles.commitFilesChangedContainer}>
              <div>
                <p className="text-bold mb-0">
                  {files.length} file{files.length === 1 ? '' : 's'} changed
                </p>
              </div>
              <DiffStats linesAdded={stats.additions} linesDeleted={stats.deletions} linesChanged={stats.additions + stats.deletions} />
            </div>
          </div>
        </div>
      </PageHeader.Description>
    </PageHeader>
  );
}
