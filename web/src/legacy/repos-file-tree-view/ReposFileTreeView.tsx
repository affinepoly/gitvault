/*
 * Ported from the legacy frontend: packages/repos-file-tree-view/components/ReposFileTreeView.tsx
 * (+ ReposFileTreeView.module.css, unchanged). Same Primer TreeView structure: directory rows that
 * expand lazily, single-child directories merged into one "a/b" row, the current path expanded
 * and marked `current`, middle/cmd-click opening a new tab.
 * Changed: no Rails tree payload or known-folders map. Each directory row loads its own children
 * with `git/trees/{sha}` when expanded, including the directories along the current path (legacy
 * received those in the payload). The current path, navigate and the folder loader come from a
 * small context instead of PathContext/useUrlCreator/useNavigate. The truncated-name tooltip
 * (PortalTooltip), ActivityBoundary, client-only files, custom icons/trailing visuals and
 * analytics are dropped.
 */
import { AlertFillIcon, FileIcon, FileSubmoduleIcon } from '@primer/octicons-react';
import { Spinner, TreeView } from '@primer/react';
import { clsx } from 'clsx';
import React, { createContext, use, useEffect, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';

import useFetchFolder, { type FetchFolderItems } from './hooks/use-fetch-folder';
import styles from './ReposFileTreeView.module.css';
import type { DirectoryItem, TreeItem } from './types';

type Navigate = (to: string) => void;

interface TreeContextValue {
  /** Path shown in the main view (legacy usePath()). */
  path: string;
  navigate: Navigate;
  fetchFolderItems: FetchFolderItems;
}

const TreeContext = createContext<TreeContextValue | null>(null);

function useTreeContext(): TreeContextValue {
  const v = use(TreeContext);
  if (!v) throw new Error('ReposFileTreeView rows need ReposFileTreeView');
  return v;
}

interface CommonProps {
  getItemUrl: (item: DirectoryItem) => string;
  onItemSelected?(): void;
  selectedItemRef?: React.Ref<HTMLElement>;
  treeName: string;
}

interface ReposFileTreeViewProps extends CommonProps {
  className?: string;
  rootItems: Array<TreeItem<DirectoryItem>>;
  path: string;
  loading: boolean;
  fetchError: boolean;
  fetchFolderItems: FetchFolderItems;
  directoryNavigateOnClick?: boolean;
}

interface FileTreeRowProps extends CommonProps {
  isActive: boolean;
  file: TreeItem<DirectoryItem>;
  navigate: Navigate;
}

interface DirectoryTreeRowProps extends CommonProps {
  directory: TreeItem<DirectoryItem>;
  isActive: boolean;
  isAncestorOfActive: boolean;
  leadingPath?: string;
  navigate: Navigate;
  navigateOnClick?: boolean;
  itemCount?: number;
}

interface DirectoryContentsProps extends CommonProps {
  directoryItems: Array<TreeItem<DirectoryItem>>;
  leadingPath?: string;
  inheritsActive?: boolean;
  directoryNavigateOnClick?: boolean;
}

const isNewTabClick = (e: React.MouseEvent<HTMLElement> | React.KeyboardEvent<HTMLElement>) =>
  e.metaKey || e.ctrlKey || (e as React.MouseEvent<HTMLElement>).button === 1;

/** Router paths live in the hash; build an absolute URL for "open in new tab". */
const newTabUrl = (to: string) => `${window.location.pathname}${window.location.search}#${to}`;

function WrappedFileTreeRow({ isActive, file, onItemSelected, getItemUrl, selectedItemRef, navigate }: FileTreeRowProps) {
  const isSubModule = file.data.contentType === 'submodule';

  const onSelect = React.useCallback(
    (e: React.MouseEvent<HTMLElement> | React.KeyboardEvent<HTMLElement>) => {
      if (isSubModule) {
        e.preventDefault();
        if (file.data.submoduleUrl) {
          window.location.href = file.data.submoduleUrl;
        }
      } else {
        const navigationTargetUrl = getItemUrl(file.data);
        if (isNewTabClick(e)) {
          window.open(newTabUrl(navigationTargetUrl), '_blank');
          e.preventDefault();
        } else if (isActive) {
          e.preventDefault();
        } else {
          onItemSelected?.();
          navigate(navigationTargetUrl);
          e.stopPropagation();
        }
      }
    },
    [file.data, getItemUrl, isActive, isSubModule, navigate, onItemSelected],
  );

  return (
    <TreeView.Item onSelect={onSelect} current={isActive} id={`${file.data.path}-item`} containIntrinsicSize={!isActive ? 'auto 2rem' : undefined}>
      <TreeView.LeadingVisual>{isSubModule ? <FileSubmoduleIcon /> : <FileIcon />}</TreeView.LeadingVisual>
      <span ref={selectedItemRef} style={{ color: isSubModule ? 'var(--fgColor-accent, var(--color-accent-fg))' : undefined }}>
        {file.data.name}
      </span>
    </TreeView.Item>
  );
}

export const FileTreeRow = React.memo(WrappedFileTreeRow);

export function WrappedDirectoryTreeRow({
  directory,
  isActive,
  isAncestorOfActive,
  leadingPath = '',
  onItemSelected,
  getItemUrl,
  selectedItemRef,
  navigate,
  navigateOnClick = true,
  treeName,
}: DirectoryTreeRowProps): React.ReactElement {
  const { fetchFolderItems } = useTreeContext();
  const [isExpanded, setExpanded] = useState(isAncestorOfActive || !!directory.autoExpand);
  const rowRef = React.useRef<HTMLElement | null>(null);

  const [fetchFolder, incrementallyShowItems, items, loading, error, clearError, totalCount] = useFetchFolder(directory, fetchFolderItems);
  const truncatedRows = totalCount - items.length;
  const pathPrefix = leadingPath ? `${leadingPath}/` : '';

  const onToggleExpanded = React.useCallback(
    (expanded: boolean) => {
      const willExpand = expanded && !isExpanded;
      if (willExpand && !loading && !error && directory.items.length > 100) {
        incrementallyShowItems();
      }
      if (expanded !== isExpanded) {
        setExpanded(expanded);
      }
    },
    [isExpanded, loading, error, directory.items.length, incrementallyShowItems],
  );

  // Load the children the first time the directory is open (legacy fetched on expand, and got
  // the directories along the current path in the payload).
  useEffect(() => {
    if (isExpanded && directory.items.length === 0 && directory.data.totalCount === undefined && !loading && !error) {
      void fetchFolder();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only when the expanded state changes
  }, [isExpanded]);

  const onClick = React.useCallback(
    (e: React.MouseEvent<HTMLElement> | React.KeyboardEvent<HTMLElement>) => {
      if (e.metaKey || e.ctrlKey || ((e as React.MouseEvent<HTMLElement>).button === 1 && navigateOnClick)) {
        window.open(newTabUrl(getItemUrl(directory.data)), '_blank');
        e.preventDefault();
      } else if (isActive) {
        e.preventDefault();
      } else {
        onItemSelected?.();
        if (navigateOnClick) {
          navigate(getItemUrl(directory.data));
        } else {
          onToggleExpanded(!isExpanded);
        }
        e.stopPropagation();
      }
    },
    [directory.data, getItemUrl, isActive, isExpanded, navigate, navigateOnClick, onItemSelected, onToggleExpanded],
  );

  // Expand when becoming active, or being an ancestor of the active path
  useEffect(() => {
    if (isAncestorOfActive && !isExpanded) {
      onToggleExpanded(true);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- We don't want to reevaluate when isExpanded changes
  }, [isAncestorOfActive]);

  const setRowRef = React.useCallback(
    (refElem: HTMLElement | null) => {
      if (selectedItemRef && isActive) {
        (selectedItemRef as (item: HTMLElement | null) => void)(refElem);
      }
      rowRef.current = refElem;
    },
    [selectedItemRef, isActive],
  );

  // combine this directory with its child if it has no files and only one child directory
  if (items.length === 1 && items[0]?.data.contentType === 'directory') {
    return (
      <DirectoryContents
        directoryItems={items}
        leadingPath={pathPrefix + directory.data.name}
        inheritsActive={isActive}
        onItemSelected={onItemSelected}
        selectedItemRef={selectedItemRef}
        getItemUrl={getItemUrl}
        directoryNavigateOnClick={navigateOnClick}
        treeName={treeName}
      />
    );
  }

  return (
    <TreeView.Item
      expanded={isExpanded}
      onExpandedChange={onToggleExpanded}
      current={isActive}
      onSelect={onClick}
      id={`${directory.data.path}-item`}
      containIntrinsicSize={!isActive ? 'auto 2rem' : undefined}
    >
      <TreeView.LeadingVisual>
        <TreeView.DirectoryIcon />
      </TreeView.LeadingVisual>
      <span ref={setRowRef}>
        {pathPrefix}
        {directory.data.name}
      </span>

      <TreeView.SubTree state={loading ? 'loading' : error ? 'error' : 'done'}>
        {error ? (
          <TreeView.ErrorDialog onRetry={() => void fetchFolder()} onDismiss={clearError}>
            There was an error loading the folder contents.
          </TreeView.ErrorDialog>
        ) : (
          <>
            <DirectoryContents
              directoryItems={items}
              onItemSelected={onItemSelected}
              selectedItemRef={selectedItemRef}
              getItemUrl={getItemUrl}
              directoryNavigateOnClick={navigateOnClick}
              treeName={treeName}
            />
            {truncatedRows > 0 && <ErrorTreeRow message={`${truncatedRows} entries not shown`} />}
          </>
        )}
      </TreeView.SubTree>
    </TreeView.Item>
  );
}

const DirectoryTreeRow = React.memo(WrappedDirectoryTreeRow);

function WrappedDirectoryContents({
  directoryItems,
  leadingPath,
  inheritsActive,
  onItemSelected,
  selectedItemRef,
  getItemUrl,
  directoryNavigateOnClick = true,
  treeName,
}: DirectoryContentsProps): React.ReactElement {
  const { path, navigate } = useTreeContext();

  return (
    <>
      {directoryItems.map((item) => {
        const isActive: boolean = path === item.data.path;
        const isAncestorOfActive = isActive || path.startsWith(`${item.data.path}/`);
        return item.data.contentType === 'directory' ? (
          <DirectoryTreeRow
            isActive={inheritsActive || isActive}
            isAncestorOfActive={isAncestorOfActive}
            key={item.data.name}
            onItemSelected={onItemSelected}
            leadingPath={leadingPath}
            directory={item}
            getItemUrl={getItemUrl}
            selectedItemRef={isAncestorOfActive ? selectedItemRef : undefined}
            navigate={navigate}
            navigateOnClick={directoryNavigateOnClick}
            itemCount={item.items.length}
            treeName={treeName}
          />
        ) : (
          <FileTreeRow
            key={item.data.name}
            onItemSelected={onItemSelected}
            file={item}
            isActive={isActive}
            getItemUrl={getItemUrl}
            selectedItemRef={isActive ? selectedItemRef : undefined}
            navigate={navigate}
            treeName={treeName}
          />
        );
      })}
    </>
  );
}

const DirectoryContents = React.memo(WrappedDirectoryContents);

export function ReposFileTreeView(props: ReposFileTreeViewProps) {
  const { rootItems, path, fetchError, loading, getItemUrl, treeName, fetchFolderItems } = props;
  const routerNavigate = useNavigate();
  // This prevents rerenders on navigation (legacy kept useNavigate's result in a ref).
  const navigateRef = React.useRef(routerNavigate);
  navigateRef.current = routerNavigate;
  const navigate = React.useCallback<Navigate>((to) => void navigateRef.current(to), []);
  const contextValue = useMemo(() => ({ path, navigate, fetchFolderItems }), [path, navigate, fetchFolderItems]);

  const onMouseDown = React.useCallback((event: React.MouseEvent) => {
    // Prevent middle click from performing a scroll so it can activate the link.
    if (event.button === 1) {
      event.preventDefault();
    }
  }, []);

  return (
    <TreeContext value={contextValue}>
      <div onMouseDown={onMouseDown} className={clsx(props.className, styles.Box)} data-testid="repos-file-tree-container">
        {loading ? (
          <div className={styles.Box_1}>
            <Spinner aria-label="Loading file tree" />
          </div>
        ) : (
          <nav aria-label="File Tree Navigation">
            <TreeView aria-label="Files">
              {fetchError && <ErrorTreeRow message="Some files could not be loaded." />}
              <DirectoryContents
                directoryItems={rootItems}
                onItemSelected={props.onItemSelected}
                selectedItemRef={props.selectedItemRef}
                directoryNavigateOnClick={props.directoryNavigateOnClick}
                getItemUrl={getItemUrl}
                treeName={treeName}
              />
            </TreeView>
          </nav>
        )}
      </div>
    </TreeContext>
  );
}

function ErrorTreeRow({ message }: { message?: string }) {
  const errorMessage = message || "Couldn't load.";
  return (
    <TreeView.Item id="error-tree-row">
      <TreeView.LeadingVisual>
        <AlertFillIcon className={styles.Octicon} />
      </TreeView.LeadingVisual>
      <div className={styles.Box_2}>{errorMessage}</div>
    </TreeView.Item>
  );
}
