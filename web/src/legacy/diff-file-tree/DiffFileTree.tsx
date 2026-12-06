/*
 * Ported from the legacy packages/diff-file-tree/DiffFileTree.tsx (DiffFileTree.module.css
 * imported unchanged). Kept: Primer TreeView with collapsed single-child directories, file rows
 * with FileStatusIcon, `current` row from the selected path digest, the directory/file
 * merge-and-sort logic (`sortByDiffOrder` or case-first alphabetical), comment and annotation
 * trailing visuals, `fileNodeRenderer`.
 * Changed: the selected digest is a prop (legacy read it from the URL hash with
 * `useSelectedDiffHash`, but our URLs use hash routing); file rows have no `#diff-…` href and
 * call `onSelect(file)` instead, so the caller scrolls to the diff. The overflow tooltips
 * (`useFileTreeTooltip`, `PortalTooltip`) are dropped; the full path is in the row title.
 * `ActivityBoundary` / feature flag and the scroll-into-view timeout are dropped.
 */
import { AlertIcon, CommentIcon, InfoIcon, XCircleFillIcon } from '@primer/octicons-react';
import { TreeView } from '@primer/react';
import { memo, useMemo, type ReactElement, type ReactNode } from 'react';
import type { DiffDelta, DirectoryNode, FileNode } from './diff-file-tree-helpers';
import { caseFirstCompare, getFileTree } from './diff-file-tree-helpers';
import { FileStatusIcon } from './FileStatusIcon';
import styles from './DiffFileTree.module.css';

export const DIFF_FILE_TREE_ID = 'diff_file_tree';

export interface FileProps {
  file: FileNode<DiffDelta>;
  depth: number;
  onSelect?: (file: FileNode<DiffDelta>) => void;
  hash: string;
}

const FileStatusIconItem = memo(function FileStatusIconItem({ changeType, isSymlink }: { changeType: string; isSymlink?: boolean }) {
  return <FileStatusIcon status={changeType} isSymlink={isSymlink} />;
});

export const File = memo(function File({ file, depth, hash, onSelect }: FileProps) {
  const totalCommentsCount = file.diff.totalCommentsCount ?? 0;
  const maxAnnotation = file.diff.highestAnnotationLevel;

  const { screenReaderText, annotationElement } = useMemo(() => {
    let text = file.fileName ?? 'This file';
    let element = null;

    if (totalCommentsCount > 0) {
      text += ` has ${totalCommentsCount < 10 ? totalCommentsCount : '9+'} ${totalCommentsCount > 1 ? 'comments' : 'comment'}`;
    }

    switch (maxAnnotation) {
      case 'WARNING':
        text += `${totalCommentsCount > 0 ? ' and' : ''} has warning annotations`;
        element = (
          <div className="pl-1 fgColor-attention">
            <AlertIcon />
          </div>
        );
        break;
      case 'NOTICE':
        text += `${totalCommentsCount > 0 ? ' and' : ''} has notice annotations`;
        element = (
          <div className="pl-1 fgColor-default">
            <InfoIcon />
          </div>
        );
        break;
      case 'FAILURE':
        text += `${totalCommentsCount > 0 ? ' and' : ''} has failure annotations`;
        element = (
          <div className="pl-1 fgColor-danger">
            <XCircleFillIcon />
          </div>
        );
        break;
    }

    return { screenReaderText: text, annotationElement: element };
  }, [file.fileName, totalCommentsCount, maxAnnotation]);

  return (
    <TreeView.Item
      aria-label={screenReaderText}
      aria-level={depth}
      current={file.diff.pathDigest === hash}
      id={`${DIFF_FILE_TREE_ID}-${file.diff.pathDigest}`}
      onSelect={() => onSelect?.(file)}
      className={styles['file-tree-row']}
    >
      <TreeView.LeadingVisual>
        <FileStatusIconItem changeType={file.diff.changeType} isSymlink={file.diff.isSymlink} />
      </TreeView.LeadingVisual>
      <span className="fgColor-default" title={file.filePath}>
        {file.fileName ?? ''}
      </span>
      {/* Don't show the unresolved comment and annotation count if it's 0 */}
      {(!!totalCommentsCount || maxAnnotation) && (
        <TreeView.TrailingVisual>
          <div className="d-flex flex-items-center flex-row">
            {!!totalCommentsCount && (
              <>
                <CommentIcon />
                <div className="ml-1 text-bold fgColor-default f6">{totalCommentsCount < 10 ? totalCommentsCount : '9+'}</div>
              </>
            )}
            {annotationElement}
          </div>
        </TreeView.TrailingVisual>
      )}
    </TreeView.Item>
  );
});

interface DirectoryProps extends Pick<FileProps, 'onSelect' | 'hash'> {
  directory: DirectoryNode<DiffDelta>;
  depth?: number;
  /**
   * Overrides the default render of <File> to allow for data modification or a custom element.
   */
  fileNodeRenderer?: (props: FileProps) => ReactNode;
  leadingPath?: string;
  /**
   * Sorts the files and directories in the order they were provided in the `diffs` prop when true.
   * If false, performs client-side sorting alphabetically with uppercase letters first.
   */
  sortByDiffOrder: boolean;
}

const Directory = memo(function DirectoryComponent({
  directory,
  depth = 0,
  leadingPath = '',
  sortByDiffOrder,
  onSelect,
  hash,
  fileNodeRenderer,
}: DirectoryProps): ReactElement {
  const pathPrefix = leadingPath ? `${leadingPath}/` : '';

  // collapse this directory if it has no files and only one child directory
  if (!directory.files.length && directory.directories.length === 1) {
    return (
      <>
        {directory.directories.map((subDirectory) => (
          <Directory
            key={subDirectory.path}
            /* Set depth to one for top-level directories that are collapsed so that tree styling is applied correctly */
            depth={depth === 0 ? 1 : depth}
            directory={subDirectory}
            leadingPath={`${pathPrefix}${directory.name}`}
            sortByDiffOrder={sortByDiffOrder}
            onSelect={onSelect}
            hash={hash}
            fileNodeRenderer={fileNodeRenderer}
          />
        ))}
      </>
    );
  }

  const contents = (
    <DirectoryRendering
      directory={directory}
      depth={depth}
      sortByDiffOrder={sortByDiffOrder}
      onSelect={onSelect}
      hash={hash}
      fileNodeRenderer={fileNodeRenderer}
    />
  );

  if (depth === 0) {
    return contents;
  }

  return (
    <TreeView.Item key={directory.path} defaultExpanded id={`${DIFF_FILE_TREE_ID}-dir-${directory.path}`}>
      <TreeView.LeadingVisual>
        <TreeView.DirectoryIcon />
      </TreeView.LeadingVisual>
      <span title={`${pathPrefix}${directory.name}`}>{`${pathPrefix}${directory.name}`}</span>
      <TreeView.SubTree>{contents}</TreeView.SubTree>
    </TreeView.Item>
  );
});

type MergedEntries = {
  path: string;
  pathType: string;
  node: FileNode<DiffDelta> | DirectoryNode<DiffDelta>;
  sortOrder: number;
};

const DirectoryRendering = memo(function DirectoryRendering({ directory, fileNodeRenderer, sortByDiffOrder, depth = 0, onSelect, hash }: DirectoryProps) {
  // Memoize the merged and sorted paths to prevent re-sorting on every render
  const mergedPaths: MergedEntries[] = useMemo(() => {
    // merge files and directories into a single array
    const paths: MergedEntries[] = directory.files
      .map((file): MergedEntries => ({ path: file.filePath, pathType: 'file', node: file, sortOrder: file.sortOrder }))
      .concat(directory.directories.map((dir): MergedEntries => ({ path: dir.path, pathType: 'directory', node: dir, sortOrder: dir.sortOrder })));

    if (sortByDiffOrder) {
      paths.sort((a, b) => a.sortOrder - b.sortOrder);
    } else {
      // sort the merged paths by path to render them in alphabetical order
      paths.sort((a, b) => caseFirstCompare(a.path, b.path));
    }

    return paths;
  }, [directory.files, directory.directories, sortByDiffOrder]);

  return (
    <>
      {mergedPaths.map((entry) => {
        if (entry.pathType === 'file') {
          if (fileNodeRenderer) {
            return fileNodeRenderer({ onSelect, hash, file: entry.node as FileNode<DiffDelta>, depth: depth + 1 });
          }
          return <File key={entry.path} depth={depth + 1} file={entry.node as FileNode<DiffDelta>} onSelect={onSelect} hash={hash} />;
        } else {
          return (
            <Directory
              key={entry.path}
              depth={depth + 1}
              directory={entry.node as DirectoryNode<DiffDelta>}
              fileNodeRenderer={fileNodeRenderer}
              sortByDiffOrder={sortByDiffOrder}
              onSelect={onSelect}
              hash={hash}
            />
          );
        }
      })}
    </>
  );
});

export interface DiffFileTreeProps extends Pick<FileProps, 'onSelect'>, Pick<DirectoryProps, 'fileNodeRenderer' | 'sortByDiffOrder'> {
  diffs: Readonly<Array<Readonly<DiffDelta>>>;
  /** Path digest of the file shown as current (legacy: from the URL hash). */
  selectedPathDigest?: string;
  className?: string;
}

export const DiffFileTree = memo(function FileTree({ diffs, fileNodeRenderer, sortByDiffOrder, className, onSelect, selectedPathDigest = '' }: DiffFileTreeProps) {
  const fileTree = useMemo(() => getFileTree<DiffDelta>(diffs), [diffs]);

  return (
    <div id={DIFF_FILE_TREE_ID}>
      <TreeView aria-label="File Tree" className={className}>
        <Directory directory={fileTree} fileNodeRenderer={fileNodeRenderer} sortByDiffOrder={sortByDiffOrder} onSelect={onSelect} hash={selectedPathDigest} />
      </TreeView>
    </div>
  );
});
