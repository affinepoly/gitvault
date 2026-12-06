/*
 * Ported from the legacy frontend: packages/repos-file-tree-view/loaders/fetch-tree.ts.
 * Changed: instead of the Rails tree payload (`{contentUrl}?noancestors=1`) one directory is
 * read from our REST API with `git/trees/{sha}` and mapped to the legacy DirectoryItem shape
 * (directories first, like the legacy payload). `fetchFileList` replaces the legacy
 * `useTreeList` endpoint used by "Go to file" with one `?recursive=1` call.
 */
import type { Client, TreeEntry } from '../../../api';
import type { RepoLoc } from '../../../app/paths';
import type { DirectoryItem } from '../types';

export type NormalizedTreePayload = {
  tree: {
    items: DirectoryItem[];
    totalCount: number;
  };
};

const contentTypeOf = (e: TreeEntry): DirectoryItem['contentType'] =>
  e.type === 'tree' ? 'directory' : e.type === 'commit' ? 'submodule' : e.mode === '120000' ? 'symlink_file' : 'file';

export const toDirectoryItems = (entries: TreeEntry[], parentPath: string): DirectoryItem[] =>
  entries
    .map((e): DirectoryItem => ({ name: e.path, path: parentPath ? `${parentPath}/${e.path}` : e.path, contentType: contentTypeOf(e), sha: e.sha }))
    .sort((a, b) => {
      const ad = a.contentType === 'directory';
      const bd = b.contentType === 'directory';
      return ad === bd ? a.name.localeCompare(b.name) : ad ? -1 : 1;
    });

export async function fetchTree(api: Client, loc: RepoLoc, sha: string, path: string): Promise<NormalizedTreePayload> {
  const tree = await api.tree(loc, sha);
  const items = toDirectoryItems(tree.tree, path);
  return { tree: { items, totalCount: items.length } };
}

export async function fetchFileList(api: Client, loc: RepoLoc, rootSha: string): Promise<string[]> {
  const tree = await api.tree(loc, rootSha, true);
  return tree.tree
    .filter((e) => e.type === 'blob')
    .map((e) => e.path)
    .sort();
}
