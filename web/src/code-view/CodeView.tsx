import { useMemo } from 'react';
import { useLocation, useParams } from 'react-router-dom';

import { useApi } from '../app/ApiContext';
import { blobPath, treePath } from '../app/paths';
import { Async, useAsync } from '../components/common';
import { Breadcrumb } from '../legacy/repos-breadcrumb/Breadcrumb';
import { RefSelector } from '../legacy/ref-selector/RefSelector';
import { ReposFileTreePane } from '../legacy/repos-file-tree-view/ReposFileTreePane';
import { useCurrentRepo } from '../repos/RepoContext';
import { BlobView } from './BlobView';
import { loadCode, type CodePayload } from './data';
import { DirectoryContent } from './DirectoryContent';
import { LatestCommitSingleLine } from './LatestCommit';
import { ReadmeSection } from './ReadmeSection';
import { RepoOverview } from './RepoOverview';
import styles from './CodeView.module.css';

/**
 * Code tab: the overview at `/{owner}/{repo}`, directories at `tree/{ref}/{path}` and files at
 * `blob/{ref}/{path}` (legacy packages/code-view pages: ReposOverviewPage, CodeViewTreeEntrypoint,
 * CodeViewBlobEntrypoint, laid out like CodeViewFileTreeLayout).
 */
export function CodeView() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const splat = useParams()['*'] ?? '';
  const { pathname } = useLocation();
  const isOverview = !/\/(tree|blob)(\/|$)/.test(pathname.slice(`/${loc.owner}/${loc.repo}`.length));
  const state = useAsync(() => loadCode(api, loc, splat, repo.default_branch), [api, loc, splat, repo.default_branch]);
  return (
    <Async state={state} label="Loading files…">
      {(data) => (isOverview ? <RepoOverview loc={loc} repo={repo} data={data} /> : <CodeViewFileTreeLayout data={data} />)}
    </Async>
  );
}

function CodeViewFileTreeLayout({ data }: { data: CodePayload }) {
  const { loc, repo } = useCurrentRepo();
  const { ref, path, blob } = data;
  const dirPath = blob ? path.split('/').slice(0, -1).join('/') : path;
  const getHref = useMemo(() => (r: string) => (blob ? blobPath(loc, r, path) : treePath(loc, r, path)), [blob, loc, path]);
  return (
    <div className={styles.Layout}>
      <div className={styles.Pane}>
        <div className={styles.PaneHeader}>
          <h2 className={styles.PaneTitle}>Files</h2>
        </div>
        <div className={styles.PaneRef}>
          <RefSelector currentCommitish={ref} defaultBranch={repo.default_branch} refs={data.refs} selectedRefType={data.refType} getHref={getHref} buttonClassName={styles.RefButton} idEnding="file-tree" />
        </div>
        <ReposFileTreePane loc={loc} commitish={ref} rootSha={data.commit.commit.tree.sha} currentPath={path} />
      </div>
      <div className={styles.Content}>
        <div className={styles.Header}>
          <Breadcrumb repo={loc} commitish={ref} path={path} isFolder={!blob} />
        </div>
        <LatestCommitSingleLine loc={loc} refName={ref} path={path} />
        {blob ? (
          <BlobView loc={loc} refName={ref} path={path} entry={blob.entry} blob={blob.blob} text={blob.text} />
        ) : (
          <>
            <DirectoryContent key={`${ref}:${path}`} loc={loc} refName={ref} path={path} entries={data.tree.tree} />
            <ReadmeSection loc={loc} refName={ref} dir={dirPath} tree={data.tree} />
          </>
        )}
      </div>
    </div>
  );
}
