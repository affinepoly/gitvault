import { Link, useNavigate } from 'react-router-dom';
import { useApi } from '../app/ApiContext';
import { repoPath } from '../app/paths';
import { ApiError, decodeBlob, type Blob, type Branch, type ShortBranch, type Tree, type TreeEntry } from '../api';
import { Async, CommitRow, Sha, plural, useAsync } from '../components/common';
import { BranchSelect } from '../components/BranchSelect';
import { Icon } from '../components/Icon';
import { Breadcrumb } from '../legacy/repos-breadcrumb/Breadcrumb';
import { ReposFileTreePane } from '../legacy/repos-file-tree-view/ReposFileTreePane';
import type { ViewProps } from './RepoPage';

interface CodeData {
  branch: Branch;
  branches: ShortBranch[];
  tree: Tree;
  blob: Blob | null;
}

export function CodeView({ id, repo, params }: ViewProps) {
  const { api } = useApi();
  const navigate = useNavigate();
  const ref = params.get('ref') || repo.default_branch;
  const pathStr = params.get('path') || '';
  const path = pathStr.split('/').filter(Boolean);
  const joined = path.join('/');

  const state = useAsync<CodeData>(async () => {
    const [branch, branches] = await Promise.all([api.branch(id, ref), api.branches(id)]);
    // Walk the path from the commit's root tree through the git object endpoints.
    let tree = await api.tree(id, branch.commit.commit.tree.sha);
    let blobEntry: TreeEntry | null = null;
    for (let i = 0; i < path.length; i++) {
      const entry = tree.tree.find((e) => e.path === path[i]);
      const where = path.slice(0, i + 1).join('/');
      if (!entry) throw new ApiError(404, `No such path: ${where}`, undefined);
      if (entry.type === 'tree') tree = await api.tree(id, entry.sha);
      else if (entry.type === 'blob' && i === path.length - 1) blobEntry = entry;
      else throw new ApiError(404, `Cannot open ${entry.type} at ${where}`, undefined);
    }
    const blob = blobEntry ? await api.blob(id, blobEntry.sha) : null;
    return { branch, branches, tree, blob };
  }, [api, id, ref, joined]);

  return (
    <Async state={state}>
      {({ branch, branches, tree, blob }) => (
        <div className="code-layout">
          <ReposFileTreePane repoId={id} commitish={ref} rootSha={branch.commit.commit.tree.sha} currentPath={joined} />
          <div className="code-main">
            <div className="toolbar">
              <label htmlFor="ref-pick" className="muted">Branch</label>
              <BranchSelect id="ref-pick" name="ref" branches={branches} value={ref} onPick={(v) => void navigate(repoPath(id, 'code', { ref: v, path: joined || undefined }))} />
              <Link className="btn" to={repoPath(id, 'branches')}>
                <Icon name="git-branch" />
                {plural(branches.length, 'branch', 'branches')}
              </Link>
              {path.length ? <Breadcrumb repo={{ id, name: repo.name }} commitish={ref} path={joined} isFolder={!blob} /> : null}
            </div>
            <ul className="Box" role="list">
              <CommitRow commit={branch.commit} className="Box-header latest-commit" />
            </ul>
            {blob ? <BlobView name={path[path.length - 1] ?? ''} blob={blob} /> : <Directory id={id} refName={ref} path={path} tree={tree} />}
          </div>
        </div>
      )}
    </Async>
  );
}

/** Blob view in the legacy BlobViewContent look: file header with line count and size. */
function BlobView({ name, blob }: { name: string; blob: Blob }) {
  const text = blob.encoding === 'base64' ? decodeBlob(blob.content) : blob.content;
  const lines = text === null ? 0 : text.split('\n').length - (text.endsWith('\n') ? 1 : 0);
  return (
    <div className="Box">
      <div className="Box-header">
        <Icon name="file" />
        <h2 className="grow file-name" style={{ margin: 0 }}>{name}</h2>
        <span className="blob-meta">{text === null ? `${blob.size} bytes` : `${lines} lines · ${blob.size} bytes`}</span>
      </div>
      {text === null ? (
        <p className="blankslate">Binary file not shown.</p>
      ) : (
        <pre className="code" tabIndex={0} aria-label="File contents">{text}</pre>
      )}
    </div>
  );
}

function Directory({ id, refName, path, tree }: { id: string; refName: string; path: string[]; tree: Tree }) {
  const entries = [...tree.tree].sort((a, b) => (a.type === b.type ? a.path.localeCompare(b.path) : a.type === 'tree' ? -1 : 1));
  return (
    <>
      {tree.truncated ? <p className="muted">This tree was truncated by the server.</p> : null}
      <ul className="Box" role="list" aria-label="Files">
        {path.length ? (
          <li className="Box-row">
            <Icon name="file-directory" />
            <Link className="grow" to={repoPath(id, 'code', { ref: refName, path: path.slice(0, -1).join('/') || undefined })} aria-label="Parent directory">..</Link>
          </li>
        ) : null}
        {entries.map((e) => (
          <li className="Box-row" key={e.path}>
            {e.type === 'tree' ? <Icon name="file-directory" label="Directory" /> : e.type === 'commit' ? <Icon name="file-submodule" label="Submodule" /> : <Icon name="file" label="File" />}
            {e.type === 'commit' ? (
              <span className="grow">{e.path} @ <Sha sha={e.sha} /></span>
            ) : (
              <Link className="grow" to={repoPath(id, 'code', { ref: refName, path: [...path, e.path].join('/') })}>{e.path}</Link>
            )}
            {e.size != null ? <span className="muted">{e.size} B</span> : null}
          </li>
        ))}
        {entries.length ? null : <li className="Box-row muted">This directory is empty.</li>}
      </ul>
    </>
  );
}
