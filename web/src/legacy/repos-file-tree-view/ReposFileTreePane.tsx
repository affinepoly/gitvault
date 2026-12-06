/*
 * Ported from the legacy frontend: packages/repos-file-tree-view/components/ReposFileTreePane.tsx
 * (+ ReposFileTreePane.module.css, unchanged). Same structure: a sticky, resizable
 * SplitPageLayout.Pane (width kept in localStorage under `codeView.tree-pane-width`) holding the
 * header (caller's `headerContent`, ref selector + search button), the "Go to file" filter and
 * the Primer TreeView; an Overlay instead of the pane between ScreenSize.large and xlarge.
 * Changed:
 * - Data: the root directory is read with `git/trees/{rootSha}` and directories load lazily
 *   (see ReposFileTreeView); no Rails payload, `foldersToFetch` or known-folders reducer.
 * - The ref selector is our <RefSelector> (legacy ReposHeaderRefSelector); the "View file on
 *   default branch" button group and the "Add file" button are dropped ("Add file" sits in the
 *   content header, code-view/edit/AddFileButton). The selector offers "Create branch" to pushers.
 * - The "Go to file" query lives here (legacy FileQueryContext); while it is set, the results
 *   replace the tree. The `t` shortcut is mounted even while the tree is collapsed so it can
 *   reopen it.
 * - No SSR branches, reverse portal, open-panel (symbol/Copilot) handling, code-center option,
 *   "Ref is invalid" row or analytics. `scrollIntoView` from @primer/behaviors is a local helper.
 */
import { Overlay, SplitPageLayout } from '@primer/react';
import { clsx } from 'clsx';
import React from 'react';

import { RepoCtx } from '../../repos/RepoContext';

import { useApi } from '../../app/ApiContext';
import { blobPath, repositoryTreePath, treePath, type RepoLoc } from '../../app/paths';
import type { RepoRefs } from '../../repos/use-refs';
import { RefSelector } from '../ref-selector/RefSelector';
import FileResultsList from './FileResultsList';
import { FindFilesShortcut } from './FindFilesShortcut';
import { ScreenSize, useScreenSize } from './hooks/use-screen-size';
import { fetchFileList, fetchTree } from './loaders/fetch-tree';
import styles from './ReposFileTreePane.module.css';
import { ReposFileTreeView } from './ReposFileTreeView';
import SearchButton from './SearchButton';
import type { CollapseTreeFunction, DirectoryItem, TreeItem } from './types';

export const TreeOverlayBreakpoint = ScreenSize.xxxlarge;

export interface RefInfo {
  /** Branch, tag or commit SHA from the URL. */
  name: string;
  refType: 'branch' | 'tag' | 'tree';
  /** Commit the ref points at. */
  currentOid: string;
  /** Root tree of that commit. */
  rootSha: string;
}

export interface ReposFileTreePaneProps {
  collapseTree: CollapseTreeFunction;
  showTree: boolean;
  onItemSelected: () => void;
  treeToggleRef: React.RefObject<HTMLButtonElement | null>;
  searchBoxRef: React.RefObject<HTMLInputElement | null>;
  repo: RepoLoc;
  defaultBranch: string;
  refs: RepoRefs;
  path: string;
  refInfo: RefInfo;
  isFilePath: boolean;
  id: string;
  onFindFilesShortcut: () => void;
  headerClassName?: string;
  paneClassName?: string;
  paneContentsClassName?: string;
  treeContainerClassName?: string;
  headerContent?: React.ReactElement;
  showFindFile?: boolean;
  directoryNavigateOnClick?: boolean;
  showRefSelectorRow?: boolean;
  paneResizable?: boolean;
}

export function ReposFileTreePane({
  collapseTree,
  showTree,
  treeToggleRef,
  onItemSelected,
  searchBoxRef,
  repo,
  defaultBranch,
  refs,
  path,
  refInfo,
  isFilePath,
  id,
  onFindFilesShortcut,
  headerClassName,
  paneClassName,
  paneContentsClassName,
  treeContainerClassName,
  headerContent,
  showFindFile = true,
  directoryNavigateOnClick = true,
  showRefSelectorRow = true,
  paneResizable = true,
}: ReposFileTreePaneProps) {
  const currentRepo = React.use(RepoCtx);
  const { api } = useApi();
  const [query, setQuery] = React.useState('');
  const scrollingRef = React.useRef<HTMLDivElement | null>(null);
  const treeBorderSentinelRef = React.useRef<HTMLDivElement | null>(null);
  const ignoreNextScrollRef = React.useRef(false);
  const selectedElementRef = React.useRef<HTMLElement | null>(null);
  const queryRef = React.useRef(query);
  queryRef.current = query;
  const { name: refName, rootSha } = refInfo;

  const { rootItems, treeLoading, fetchError } = useRootItems(repo, rootSha);

  const fetchFolderItems = React.useCallback((item: DirectoryItem) => fetchTree(api, repo, item.sha ?? '', item.path), [api, repo]);
  const loadFiles = React.useCallback(() => fetchFileList(api, repo, rootSha), [api, repo, rootSha]);
  const getTreeItemUrl = React.useCallback(
    (item: DirectoryItem) => repositoryTreePath({ repo, commitish: refName, path: item.path, action: item.contentType === 'directory' ? 'tree' : 'blob' }),
    [repo, refName],
  );
  const getSearchResultUrl = React.useCallback((p: string) => blobPath(repo, refName, p), [repo, refName]);
  const getRefHref = React.useCallback((r: string) => (isFilePath ? blobPath(repo, r, path) : treePath(repo, r, path)), [isFilePath, repo, path]);

  React.useEffect(() => {
    if (!showTree || query) {
      selectedElementRef.current = null;
    }
  }, [showTree, query]);

  const focusActiveItem = React.useCallback(
    (selectedItemElement: HTMLElement | null) => {
      if (showTree && !queryRef.current && scrollingRef.current && selectedItemElement) {
        // On becoming visible, the tree should scroll to the selected item ("block: center").
        scrollToCenter(selectedItemElement, scrollingRef.current);
      }
    },
    [showTree],
  );

  const setSelectedItemRef = React.useCallback(
    (selectedItemElement: HTMLElement | null) => {
      if (selectedItemElement && ignoreNextScrollRef.current) {
        ignoreNextScrollRef.current = false;
      } else if (selectedElementRef.current !== selectedItemElement) {
        focusActiveItem(selectedItemElement);
      }
      selectedElementRef.current = selectedItemElement;
    },
    [focusActiveItem],
  );

  const setScrollingRef = React.useCallback(
    (element: HTMLDivElement | null) => {
      scrollingRef.current = element;
      // Focus after the scrollable container renders (pane or overlay).
      if (element) focusActiveItem(selectedElementRef.current);
    },
    [focusActiveItem],
  );

  const { screenSize } = useScreenSize();
  const showTreeOverlay = screenSize < ScreenSize.xlarge && screenSize >= ScreenSize.large;

  const onTreeItemSelected = React.useCallback(() => {
    if (!showTreeOverlay) {
      onItemSelected();
    }
    ignoreNextScrollRef.current = true;
  }, [onItemSelected, showTreeOverlay]);

  const onSearchResultSelected = React.useCallback(() => {
    setQuery('');
    onItemSelected();
  }, [onItemSelected]);

  const exitOverlay = React.useCallback(() => {
    if (window.matchMedia(`(min-width: ${ScreenSize.large + 1}px) and (max-width: ${ScreenSize.xxxxlarge - 1}px)`).matches) {
      collapseTree({ setPreference: false });
    }
  }, [collapseTree]);

  const paneContents = (
    <div id={id} className={clsx(styles.PaneContents, paneContentsClassName)}>
      <div className={clsx(headerClassName, styles.Box_1)}>
        {headerContent}
        {showRefSelectorRow && (
          <div className={styles.Box_2}>
            <div className={styles.Box_3}>
              <RefSelector
                currentCommitish={refName}
                defaultBranch={defaultBranch}
                refs={refs}
                selectedRefType={refInfo.refType}
                getHref={getRefHref}
                buttonClassName="react-repos-tree-pane-ref-selector width-full ref-selector-class"
                idEnding="repos-file-tree"
                canCreate={!!currentRepo?.repo.permissions?.push}
              />
            </div>
            <div className={styles.Box_4}>
              <SearchButton onClick={exitOverlay} />
            </div>
          </div>
        )}
      </div>

      {showFindFile && (
        <FileResultsList
          key={rootSha}
          loadFiles={loadFiles}
          path={path}
          query={query}
          setQuery={setQuery}
          getItemUrl={getSearchResultUrl}
          onItemSelected={onSearchResultSelected}
          searchBoxRef={searchBoxRef}
          className={styles.FileResultsList}
        />
      )}
      {!query && <TreeBorder scrollingRef={scrollingRef} sentinelRef={treeBorderSentinelRef} />}
      <div ref={setScrollingRef} className={styles.Box_5} hidden={!!query}>
        {/* 1px sentinel inside the scroll container for IntersectionObserver — zero-height targets are unreliable across browsers */}
        <div ref={treeBorderSentinelRef} style={{ height: 1, marginTop: -1, width: '100%', flexShrink: 0 }} />
        <ReposFileTreeView
          key={`${refName}:${rootSha}`}
          rootItems={rootItems}
          path={path}
          selectedItemRef={setSelectedItemRef}
          onItemSelected={onTreeItemSelected}
          loading={treeLoading}
          fetchError={fetchError}
          fetchFolderItems={fetchFolderItems}
          directoryNavigateOnClick={directoryNavigateOnClick}
          getItemUrl={getTreeItemUrl}
          className={treeContainerClassName}
          treeName={refName}
        />
      </div>
    </div>
  );

  return (
    <>
      {showFindFile && <FindFilesShortcut inputRef={searchBoxRef} onFindFilesShortcut={onFindFilesShortcut} />}
      <SplitPageLayout.Pane
        position="start"
        sticky
        padding="none"
        width="large"
        resizable={paneResizable}
        widthStorageKey="codeView.tree-pane-width"
        divider={{ regular: 'none', narrow: 'none' }}
        className={clsx(styles.Pane, !showTree && styles.HideTree, showTreeOverlay ? styles.HidePaneWithTreeOverlay : styles.HidePane, paneClassName)}
      >
        {showTree && !showTreeOverlay && paneContents}
      </SplitPageLayout.Pane>

      {showTree && showTreeOverlay && (
        <Overlay className={styles.Overlay} returnFocusRef={treeToggleRef} onClickOutside={exitOverlay} onEscape={exitOverlay} top={0} position="fixed">
          {paneContents}
        </Overlay>
      )}
    </>
  );
}

/** Root directory items for a commit (legacy: the `''` folder of the file tree payload). */
function useRootItems(repo: RepoLoc, rootSha: string) {
  const { api } = useApi();
  const [state, setState] = React.useState<{ sha: string; items: Array<TreeItem<DirectoryItem>>; error: boolean } | null>(null);
  React.useEffect(() => {
    let live = true;
    fetchTree(api, repo, rootSha, '').then(
      (payload) => live && setState({ sha: rootSha, items: payload.tree.items.map((data) => ({ items: [], data })), error: false }),
      () => live && setState({ sha: rootSha, items: [], error: true }),
    );
    return () => {
      live = false;
    };
  }, [api, repo, rootSha]);
  const current = state?.sha === rootSha ? state : null;
  return { rootItems: current?.items ?? [], treeLoading: !current, fetchError: !!current?.error };
}

/** Scroll `element` to the middle of `container` when it is out of view (legacy scrollIntoView with half-height margins). */
function scrollToCenter(element: HTMLElement, container: HTMLElement) {
  const e = element.getBoundingClientRect();
  const c = container.getBoundingClientRect();
  if (e.top >= c.top && e.bottom <= c.bottom) return;
  container.scrollTop += e.top - c.top - (container.clientHeight - e.height) / 2;
}

function TreeBorder({ scrollingRef, sentinelRef }: { scrollingRef: React.RefObject<HTMLDivElement | null>; sentinelRef: React.RefObject<HTMLDivElement | null> }) {
  const [visible, setVisible] = React.useState(false);

  React.useEffect(() => {
    const sentinel = sentinelRef.current;
    if (!sentinel || !scrollingRef.current) return;

    const observer = new IntersectionObserver(
      ([entry]) => {
        // When the sentinel scrolls out of view, the container is scrolled down
        setVisible(!!entry && !entry.isIntersecting);
      },
      { root: scrollingRef.current, threshold: 0 },
    );

    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [scrollingRef, sentinelRef]);

  return visible ? <div className={styles.Box_8} /> : null;
}
