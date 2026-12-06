import { ApiError, decodeBlob, repoBase, type Blob, type Client, type Commit, type Tree, type TreeEntry } from '../api';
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

/**
 * Resolve `{ref}/{path}` from the URL splat and walk the git trees down to the path.
 * To keep the request chain short, the commit and the root tree (`git/trees/{ref}`) are fetched
 * for a guessed ref (the default branch, or the first path segment) at the same time as the
 * branch/tag list; only a ref with slashes needs a second round. The latest-commit lookup for
 * the path is started here too, so the LatestCommit component finds it in the client cache.
 */
export async function loadCode(api: Client, loc: RepoLoc, splat: string, defaultBranch: string): Promise<CodePayload> {
  const clean = splat.replace(/^\/+|\/+$/g, '');
  const guess = clean ? (clean.split('/')[0] ?? defaultBranch) : defaultBranch;
  const fetchRoot = async (ref: string): Promise<[Commit, Tree]> => {
    const [commit, tree] = await Promise.all([api.commit(loc, ref), api.tree(loc, ref).catch(() => null)]);
    // The backend answers `git/trees/{ref}` with the commit SHA in `sha`; accept either and use the tree SHA.
    if (!tree || (tree.sha !== commit.commit.tree.sha && tree.sha !== commit.sha)) return [commit, await api.tree(loc, commit.commit.tree.sha)];
    const root = { ...tree, sha: commit.commit.tree.sha };
    api.prime(`${repoBase(loc)}/git/trees/${root.sha}`, root);
    return [commit, root];
  };
  const early = fetchRoot(guess);
  early.catch(() => {});
  const refs = await loadRefs(api, loc);
  const { ref, path } = clean ? splitRefPath(clean, refNames(refs)) : { ref: defaultBranch, path: '' };
  void api.commits(loc, { sha: ref, path: path || undefined, perPage: 1 }).catch(() => {});
  const refType = refs.branches.some((b) => b.name === ref) ? 'branch' : refs.tags.some((t) => t.name === ref) ? 'tag' : 'tree';
  const [commit, rootTree] = await (ref === guess ? early : fetchRoot(ref));
  const parts = path.split('/').filter(Boolean);
  let tree: Tree = rootTree;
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
