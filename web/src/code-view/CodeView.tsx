import { SplitPageLayout } from '@primer/react';
import { useCallback, useMemo, useState } from 'react';
import { useLocation, useParams } from 'react-router-dom';

import { useApi } from '../app/ApiContext';
import { blobPath, treePath } from '../app/paths';
import { Async, useAsync, type AsyncState } from '../components/common';
import { Breadcrumb } from '../legacy/repos-breadcrumb/Breadcrumb';
import { RefSelector } from '../legacy/ref-selector/RefSelector';
import { ScreenSize } from '../legacy/repos-file-tree-view/hooks/use-screen-size';
import { useTreePane } from '../legacy/repos-file-tree-view/hooks/use-tree-pane';
import { ReposFileTreePane } from '../legacy/repos-file-tree-view/ReposFileTreePane';
import { useCurrentRepo } from '../repos/RepoContext';
import { BlobView } from './BlobView';
import { AddFileButton } from './edit/AddFileButton';
import { loadCode, type CodePayload } from './data';
import { DirectoryContent } from './DirectoryContent';
import { LatestCommitSingleLine } from './LatestCommit';
import { ReadmeSection } from './ReadmeSection';
import { RepoOverview } from './RepoOverview';
import styles from './CodeView.module.css';

/**
 * Code tab: the overview at `/{owner}/{repo}`, directories at `tree/{ref}/{path}` and files at
 * `blob/{ref}/{path}` (legacy packages/code-view pages: ReposOverviewPage, CodeViewTreeEntrypoint,
 * CodeViewBlobEntrypoint).
 */
export function CodeView() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const splat = useParams()['*'] ?? '';
  const { pathname } = useLocation();
  const isOverview = !/\/(tree|blob)(\/|$)/.test(pathname.slice(`/${loc.owner}/${loc.repo}`.length));
  const state = useAsync(() => loadCode(api, loc, splat, repo.default_branch), [api, loc, splat, repo.default_branch]);
  // Keep the last loaded page so the file tree layout stays mounted (expanded folders, scroll,
  // filter) while the next path loads; only the content column shows the loading state.
  const [shown, setShown] = useState<CodePayload | null>(null);
  if (state.status === 'ok' && state.data !== shown) setShown(state.data);

  if (isOverview || !shown) {
    return (
      <Async state={state} label="Loading files…">
        {(data) => (isOverview ? <RepoOverview loc={loc} repo={repo} data={data} /> : <CodeViewFileTreeLayout data={data} state={state} />)}
      </Async>
    );
  }
  return <CodeViewFileTreeLayout data={state.status === 'ok' ? state.data : shown} state={state} />;
}

const REPOS_FILE_TREE_ID = 'repos-file-tree';
const REPOS_FILE_TREE_SIDEBAR_ID = 'repos-file-tree-sidebar';

/**
 * Split layout ported from the legacy frontend: packages/code-view/pages/CodeViewFileTreeLayout.tsx
 * with components/SharedPageLayout.tsx (SplitPageLayout with the tree pane at the start and the
 * content hidden on narrow screens while the tree is open) and the collapsed-tree part of
 * components/headers/CodeViewHeader.tsx (expand button + ref selector before the breadcrumb).
 * Changed: the tree pane state (useTreePane) lives here instead of CodeViewLayout/TreePaneContext;
 * the Copilot side panel, symbol pane, banners, footer hiding and focus toggling are dropped.
 * CodeView.module.css re-writes the stripped CodeViewFileTreeLayout/SharedPageLayout rules.
 */
function CodeViewFileTreeLayout({ data, state }: { data: CodePayload; state: AsyncState<CodePayload> }) {
  const { loc, repo } = useCurrentRepo();
  const { ref, path, blob } = data;
  const treePaneState = useTreePane(REPOS_FILE_TREE_ID);
  const { isTreeExpanded, expandTree, collapseTree, treeToggleElement } = treePaneState;
  const getHref = useMemo(() => (r: string) => (blob ? blobPath(loc, r, path) : treePath(loc, r, path)), [blob, loc, path]);
  const refInfo = useMemo(
    () => ({ name: ref, refType: data.refType, currentOid: data.commit.sha, rootSha: data.commit.commit.tree.sha }),
    [ref, data.refType, data.commit.sha, data.commit.commit.tree.sha],
  );

  // When a tree item is selected, collapse the tree if the screen is small
  const onTreeItemSelected = useCallback(() => {
    if (window.matchMedia(`(max-width: ${ScreenSize.large - 1}px)`).matches) {
      collapseTree({ focus: null });
    }
  }, [collapseTree]);

  // `t`: open the tree if needed and focus "Go to file" (legacy CodeViewLayout onFindFilesShortcut).
  const onFindFilesShortcut = useCallback(() => {
    if (!isTreeExpanded || window.matchMedia(`(max-width: ${ScreenSize.large - 1}px)`).matches) {
      expandTree({ focus: 'search' });
    }
  }, [expandTree, isTreeExpanded]);

  return (
    <SplitPageLayout>
      <div id={REPOS_FILE_TREE_SIDEBAR_ID} className={styles.sidebar}>
        <ReposFileTreePane
          id={REPOS_FILE_TREE_ID}
          repo={loc}
          defaultBranch={repo.default_branch}
          refs={data.refs}
          refInfo={refInfo}
          path={path}
          isFilePath={!!blob}
          collapseTree={collapseTree}
          showTree={isTreeExpanded}
          onItemSelected={onTreeItemSelected}
          treeToggleRef={treePaneState.treeToggleRef}
          searchBoxRef={treePaneState.searchBoxRef}
          onFindFilesShortcut={onFindFilesShortcut}
          paneClassName={styles.pane}
          headerContent={
            <div className="d-flex width-full mb-3 flex-items-center">
              {isTreeExpanded && treeToggleElement}
              <h2 className={styles.heading}>Files</h2>
            </div>
          }
        />
      </div>
      <SplitPageLayout.Content as="div" padding="none" width="full" hidden={{ narrow: isTreeExpanded }}>
        <div className={styles.content} data-selector="repos-split-pane-content">
          <div className={styles.header}>
            {!isTreeExpanded ? (
              <div className={styles.collapsedHeader}>
                <div className={styles.collapsedTreeToggle}>{treeToggleElement}</div>
                <RefSelector currentCommitish={ref} defaultBranch={repo.default_branch} refs={data.refs} selectedRefType={data.refType} getHref={getHref} canCreate={!!repo.permissions?.push} idEnding="repos-header-ref-selector-wide" />
              </div>
            ) : null}
            <div className={styles.breadcrumb}>
              <Breadcrumb repo={loc} commitish={ref} path={path} isFolder={!blob} />
            </div>
            {!blob ? <AddFileButton loc={loc} refName={ref} path={path} canEdit={data.refType === 'branch' && !!repo.permissions?.push} /> : null}
          </div>
          {state.status === 'ok' ? (
            <>
              <LatestCommitSingleLine loc={loc} refName={ref} path={path} />
              {blob ? (
                <BlobView loc={loc} refName={ref} refType={data.refType} canPush={repo.permissions?.push ?? false} path={path} entry={blob.entry} blob={blob.blob} text={blob.text} />
              ) : (
                <>
                  <DirectoryContent key={`${ref}:${path}`} loc={loc} refName={ref} path={path} entries={data.tree.tree} />
                  <ReadmeSection loc={loc} refName={ref} dir={path} tree={data.tree} />
                </>
              )}
            </>
          ) : (
            <Async state={state} label="Loading files…">
              {() => null}
            </Async>
          )}
        </div>
      </SplitPageLayout.Content>
    </SplitPageLayout>
  );
}
