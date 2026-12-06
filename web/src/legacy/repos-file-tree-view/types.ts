/*
 * Types for the file tree, after the legacy `@gitvault-ui/code-view-types` (DirectoryItem,
 * Collapse/ExpandTreeFunction) and packages/repos-file-tree-view/types/tree-item.ts.
 * Changed: DirectoryItem carries the git object `sha` so directories can be loaded lazily with
 * `git/trees/{sha}`; client-only files and server-compacted ("simplified") paths are dropped.
 */
export interface DirectoryItem {
  name: string;
  path: string;
  contentType: 'directory' | 'file' | 'submodule' | 'symlink_file';
  /** Git object SHA (the tree SHA for directories). */
  sha?: string;
  totalCount?: number;
  submoduleUrl?: string;
}

export interface TreeItem<T> {
  items: Array<TreeItem<T>>;
  data: T;
  autoExpand?: boolean;
}

export type TreePaneFocus = 'toggleButton' | 'search' | null;
export type ExpandTreeFunction = (options?: { focus?: TreePaneFocus; setPreference?: boolean }) => void;
export type CollapseTreeFunction = (options?: { focus?: TreePaneFocus; setPreference?: boolean }) => void;
