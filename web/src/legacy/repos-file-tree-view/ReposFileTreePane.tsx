/*
 * File tree side pane, after the legacy packages/repos-file-tree-view
 * (ReposFileTreePane.tsx / ReposFileTreeView.tsx). The legacy view is built
 * on Primer's TreeView and a Rails tree-list payload; here it is a plain
 * nested list that loads each directory lazily with `git/trees/{sha}` and
 * opens the directories along the current path. Search, overlay mode and
 * the pane resize handle are not ported.
 */
import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { useApi } from '../../app/ApiContext';
import { repositoryTreePath } from '../../app/paths';
import { Icon } from '../../components/Icon';
import type { TreeEntry } from '../../api';
import styles from './ReposFileTreePane.module.css';

interface PaneProps {
  repoId: string;
  commitish: string;
  rootSha: string;
  /** Path currently shown in the main view ('' for the root). */
  currentPath: string;
}

export function ReposFileTreePane({ repoId, commitish, rootSha, currentPath }: PaneProps) {
  return (
    <nav className={styles.Pane} aria-label="File tree">
      <h2 className={styles.Title}>Files</h2>
      <TreeLevel repoId={repoId} commitish={commitish} sha={rootSha} prefix="" currentPath={currentPath} />
    </nav>
  );
}

const sortEntries = (entries: TreeEntry[]) =>
  [...entries].sort((a, b) => (a.type === b.type ? a.path.localeCompare(b.path) : a.type === 'tree' ? -1 : 1));

function TreeLevel({ repoId, commitish, sha, prefix, currentPath }: { repoId: string; commitish: string; sha: string; prefix: string; currentPath: string }) {
  const { api } = useApi();
  const [entries, setEntries] = useState<TreeEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    api.tree(repoId, sha).then(
      (t) => live && setEntries(sortEntries(t.tree)),
      (e: unknown) => live && setError(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      live = false;
    };
  }, [api, repoId, sha]);

  if (error) return <p className={styles.Error}>{error}</p>;
  if (!entries) return <p className={styles.Loading} aria-busy="true">Loading…</p>;
  return (
    <ul className={styles.List} role="list">
      {entries.map((e) => (
        <TreeNode key={e.path} entry={e} repoId={repoId} commitish={commitish} prefix={prefix} currentPath={currentPath} />
      ))}
    </ul>
  );
}

function TreeNode({ entry, repoId, commitish, prefix, currentPath }: { entry: TreeEntry; repoId: string; commitish: string; prefix: string; currentPath: string }) {
  const path = prefix ? `${prefix}/${entry.path}` : entry.path;
  const onPath = currentPath === path || currentPath.startsWith(`${path}/`);
  const [open, setOpen] = useState(onPath);
  useEffect(() => {
    if (onPath) setOpen(true);
  }, [onPath]);
  const current = currentPath === path;

  if (entry.type === 'commit') {
    return (
      <li className={styles.Item}>
        <span className={styles.Row}>
          <Icon name="file-submodule" label="Submodule" /> {entry.path}
        </span>
      </li>
    );
  }
  const link = (
    <Link to={repositoryTreePath({ repoId, commitish, path })} className={styles.Link} aria-current={current ? 'page' : undefined}>
      {entry.path}
    </Link>
  );
  if (entry.type === 'blob') {
    return (
      <li className={styles.Item}>
        <span className={`${styles.Row} ${current ? styles.Current : ''}`}>
          <span className={styles.Spacer} />
          <Icon name="file" />
          {link}
        </span>
      </li>
    );
  }
  return (
    <li className={styles.Item}>
      <span className={`${styles.Row} ${current ? styles.Current : ''}`}>
        <button type="button" className={styles.Toggle} aria-expanded={open} aria-label={`${open ? 'Collapse' : 'Expand'} ${entry.path}`} onClick={() => setOpen(!open)}>
          <span className={open ? styles.ChevronOpen : undefined}>
            <Icon name="chevron-right" />
          </span>
        </button>
        <Icon name="file-directory" />
        {link}
      </span>
      {open ? <TreeLevel repoId={repoId} commitish={commitish} sha={entry.sha} prefix={path} currentPath={currentPath} /> : null}
    </li>
  );
}
