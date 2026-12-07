/*
 * Ported from the legacy frontend: packages/code-view-shared/components/directory/DirectoryContent/
 * (DirectoryContent.tsx, DirectoryRow.tsx, Cells.tsx, Table.tsx). Kept: table structure, the
 * small/large screen name cells, the parent-directory row, the overview variant with the latest
 * commit bar in the table header and "View all files" truncation, global `react-directory-*`
 * class names. Changed: rows come from `git/trees`; the last commit per entry comes from
 * `GET /commits?path=&per_page=1` (first ENTRY_COMMIT_LIMIT entries only); drop zone, keyboard
 * commands and focus hints dropped. CSS rules re-written (stripped from the dump).
 */
import { str } from '../api/shape';
import { FileDirectoryFillIcon, FileIcon, FileSubmoduleIcon, FileSymlinkFileIcon } from '@primer/octicons-react';
import { Link as PrimerLink, Truncate } from '@primer/react';
import { RelativeTime } from '../components/RelativeTime';
import { SkeletonText } from '@primer/react/experimental';
import { clsx } from 'clsx';
import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';

import type { Commit, TreeEntry } from '../api';
import { useApi } from '../app/ApiContext';
import { blobPath, commitPath, treePath, type RepoLoc } from '../app/paths';
import { sortEntries } from './data';
import { LatestCommitContent } from './LatestCommit';
import styles from './DirectoryContent.module.css';
import legacy from '../styles/legacy.module.css';

const TRUNCATION_THRESHOLD = 10;
/** Per-entry last-commit lookups cost one request each. */
const ENTRY_COMMIT_LIMIT = 50;

type CommitInfo = Record<string, Commit | null>;

function useCommitInfo(loc: RepoLoc, refName: string, dir: string, entries: TreeEntry[]): CommitInfo {
  const { api } = useApi();
  const [info, setInfo] = useState<CommitInfo>({});
  useEffect(() => {
    let live = true;
    setInfo({});
    for (const e of entries.slice(0, ENTRY_COMMIT_LIMIT)) {
      const path = dir ? `${dir}/${e.path}` : e.path;
      api.commits(loc, { sha: refName, path, perPage: 1 }).then(
        (r) => live && setInfo((m) => ({ ...m, [e.path]: r.commits[0] ?? null })),
        () => live && setInfo((m) => ({ ...m, [e.path]: null })),
      );
    }
    return () => {
      live = false;
    };
  }, [api, loc, refName, dir, entries]);
  return info;
}

export function DirectoryContent({ loc, refName, path, entries: rawEntries, overview = false }: { loc: RepoLoc; refName: string; path: string; entries: TreeEntry[]; overview?: boolean }) {
  const [entries] = useState(() => sortEntries(rawEntries));
  const commitInfo = useCommitInfo(loc, refName, path, entries);
  const [isTruncated, setIsTruncated] = useState(overview);
  const isSubdirectory = path !== '';
  const parent = path.split('/').slice(0, -1).join('/');
  const itemUrl = (e: TreeEntry) => {
    const p = path ? `${path}/${e.path}` : e.path;
    return e.type === 'tree' ? treePath(loc, refName, p) : blobPath(loc, refName, p);
  };

  return (
    <div>
      {overview ? (
        <div className={clsx(styles.OverviewCommit, 'bgColor-muted p-1 border border-bottom-0 rounded-top-2')}>
          <LatestCommitContent loc={loc} refName={refName} path={path} />
        </div>
      ) : null}
      <h2 className="sr-only" id="folders-and-files">
        Folders and files
      </h2>
      <table aria-labelledby="folders-and-files" className={clsx(styles.Table, overview && styles.OverviewTable)}>
        <thead className={clsx(styles.Head, overview && styles.OverviewHeaderRow)}>
          <tr className={styles.HeadRow}>
            <th colSpan={2} className={styles.NameSmall}>
              <span className="text-bold">Name</span>
            </th>
            <th colSpan={1} className={styles.NameLarge}>
              <span className="text-bold">Name</span>
            </th>
            <th className="hide-sm">
              <Truncate inline title="Last commit message" className="width-fit">
                <span className="text-bold">Last commit message</span>
              </Truncate>
            </th>
            <th colSpan={1} className={styles.DateHead}>
              <Truncate inline title="Last commit date" className="width-fit">
                <span className="text-bold">Last commit date</span>
              </Truncate>
            </th>
          </tr>
        </thead>
        <tbody>
          {isSubdirectory ? (
            <tr className={styles.Row} id="folder-row-0">
              <td colSpan={3} className="f5 text-normal px-3">
                <h3 className="sr-only">parent directory</h3>
                <PrimerLink aria-label="Parent directory" data-testid="up-tree" as={Link} muted to={treePath(loc, refName, parent)} className={styles.UpLink}>
                  <div className={clsx('width-full', styles.UpBox)}>
                    <FileDirectoryFillIcon size="small" className={styles.UpIcon} />
                    ..
                  </div>
                </PrimerLink>
              </td>
            </tr>
          ) : null}
          {entries.map((item, index) => (
            <DirectoryRow
              key={item.path}
              loc={loc}
              item={item}
              href={itemUrl(item)}
              commit={item.path in commitInfo ? commitInfo[item.path] : index < ENTRY_COMMIT_LIMIT ? undefined : null}
              className={isTruncated && index >= TRUNCATION_THRESHOLD ? 'd-none' : undefined}
              index={isSubdirectory ? index + 1 : index}
            />
          ))}
          {isTruncated && entries.length > TRUNCATION_THRESHOLD ? (
            <tr className={styles.ViewAllRow} data-testid="view-all-files-row">
              <td colSpan={3} onClick={() => setIsTruncated(false)} className={styles.ViewAllCell}>
                <div>
                  <PrimerLink as="button" onClick={() => setIsTruncated(false)}>
                    Show all files
                  </PrimerLink>
                </div>
              </td>
            </tr>
          ) : null}
          {entries.length === 0 ? (
            <tr className={styles.Row}>
              <td colSpan={3} className="px-3 fgColor-muted">
                This directory is empty.
              </td>
            </tr>
          ) : null}
        </tbody>
      </table>
    </div>
  );
}

function DirectoryRow({ loc, item, href, commit, className, index }: { loc: RepoLoc; item: TreeEntry; href: string; commit: Commit | null | undefined; className?: string; index: number }) {
  const name = (
    <div className="react-directory-filename-column">
      <IconCell item={item} />
      <div className="overflow-hidden">
        <div className="react-directory-filename-cell">
          <div className="react-directory-truncate">
            {item.type === 'commit' ? (
              <span title={item.path} style={{ color: 'var(--fgColor-accent)' }}>
                {item.path} @ {item.sha.slice(0, 7)}
              </span>
            ) : (
              <Link title={item.path} aria-label={`${item.path}, (${item.type === 'tree' ? 'Directory' : 'File'})`} className={legacy.linkPrimary} to={href}>
                {item.path}
              </Link>
            )}
          </div>
        </div>
      </div>
    </div>
  );
  return (
    <tr className={clsx('react-directory-row', styles.Row, className)} id={`folder-row-${index}`}>
      <td className="react-directory-row-name-cell-small-screen" colSpan={2}>
        {name}
      </td>
      <td className="react-directory-row-name-cell-large-screen" colSpan={1}>
        {name}
      </td>
      <td className="react-directory-row-commit-cell">
        {commit === undefined ? (
          <SkeletonText />
        ) : commit ? (
          <div className="react-directory-commit-message">
            <Link className={legacy.linkSecondary} to={commitPath(loc, commit.sha)} title={str(commit.commit?.message)}>
              {str(commit.commit?.message).split('\n')[0]}
            </Link>
          </div>
        ) : null}
      </td>
      <td>
        {commit === undefined ? (
          <SkeletonText />
        ) : commit ? (
          <div className="react-directory-commit-age">
            <RelativeTime datetime={commit.commit.committer.date} tense="past" />
          </div>
        ) : null}
      </td>
    </tr>
  );
}

function IconCell({ item }: { item: TreeEntry }) {
  if (item.type === 'tree') return <FileDirectoryFillIcon className="icon-directory" />;
  if (item.type === 'commit') return <FileSubmoduleIcon className="icon-directory" />;
  if (item.mode === '120000') return <FileSymlinkFileIcon className="icon-directory" />;
  return <FileIcon className="color-fg-muted fgColor-muted" />;
}
