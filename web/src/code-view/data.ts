import { ApiError, decodeBlob, type Blob, type Client, type Commit, type Tree, type TreeEntry } from '../api';
import { splitRefPath, type RepoLoc } from '../app/paths';
import { loadRefs, refNames, type RepoRefs } from '../repos/use-refs';

/** Everything a code view page needs (legacy code-view payload, assembled from REST calls). */
export interface CodePayload {
  refs: RepoRefs;
  /** Ref name from the URL (branch, tag or SHA). */
  ref: string;
  refType: 'branch' | 'tag' | 'tree';
  /** Path below the root, '' for the root. */
  path: string;
  commit: Commit;
  /** Directory listing: the path itself, or the parent directory of a file. */
  tree: Tree;
  /** Set when the path is a file. */
  blob: { entry: TreeEntry; blob: Blob; text: string | null } | null;
}

export const sortEntries = (entries: TreeEntry[]) =>
  [...entries].sort((a, b) => (a.type === b.type ? a.path.localeCompare(b.path) : a.type === 'tree' ? -1 : b.type === 'tree' ? 1 : a.path.localeCompare(b.path)));

/** Resolve `{ref}/{path}` from the URL splat and walk the git trees down to the path. */
export async function loadCode(api: Client, loc: RepoLoc, splat: string, defaultBranch: string): Promise<CodePayload> {
  const refs = await loadRefs(api, loc);
  const { ref, path } = splat ? splitRefPath(splat, refNames(refs)) : { ref: defaultBranch, path: '' };
  const refType = refs.branches.some((b) => b.name === ref) ? 'branch' : refs.tags.some((t) => t.name === ref) ? 'tag' : 'tree';
  const commit = await api.commit(loc, ref);
  const parts = path.split('/').filter(Boolean);
  let tree = await api.tree(loc, commit.commit.tree.sha);
  let blob: CodePayload['blob'] = null;
  for (let i = 0; i < parts.length; i++) {
    const entry = tree.tree.find((e) => e.path === parts[i]);
    const where = parts.slice(0, i + 1).join('/');
    if (!entry) throw new ApiError(404, `Path not found: ${where}`, undefined);
    if (entry.type === 'tree') tree = await api.tree(loc, entry.sha);
    else if (entry.type === 'blob' && i === parts.length - 1) {
      const b = await api.blob(loc, entry.sha);
      blob = { entry, blob: b, text: b.encoding === 'base64' ? decodeBlob(b.content) : b.content };
    } else throw new ApiError(404, `Cannot open ${entry.type} at ${where}`, undefined);
  }
  return { refs, ref, refType, path: parts.join('/'), commit, tree, blob };
}

const README = /^readme(\.(md|markdown|mdown|txt|rst))?$/i;
export const findReadme = (tree: Tree): TreeEntry | undefined =>
  sortEntries(tree.tree).find((e) => e.type === 'blob' && README.test(e.path));

export const isMarkdown = (name: string) => /\.(md|markdown|mdown|mkdn)$/i.test(name);
